package com.evmach.modbridge.features.player;

import com.evmach.modbridge.core.Capabilities;
import com.evmach.modbridge.features.companion.CompanionShared;
import com.evmach.modbridge.features.util.ProtoValues;
import com.evmach.modbridge.protocol.v1.CommandReply;
import com.evmach.modbridge.protocol.v1.CommandResult;
import com.evmach.modbridge.server.Results;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import net.minecraft.core.BlockPos;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.phys.Vec3;

/**
 * Ação {@code craft} (protocolo 1.7): fabrica no inventário do JOGADOR, como o parceiro faz na mochila dele — o plano
 * do parceiro (receitas de bancada do jogo, intermediários como tábuas e gravetos, o limite de nós/tempo do
 * planejador) e a fabricação real com o que o jogador tem (inventário principal e mão secundária; a armadura não
 * entra). Receita 3x3 exige uma mesa de trabalho a até {@value #TABLE_RADIUS_LABEL} blocos do jogador; sem ela, nada é
 * fabricado e {@code missing} = ["crafting_table_nearby"] (quem põe a mesa é o host).
 *
 * <p>Índice de receitas ainda montando (primeiros segundos do servidor, depois de um /reload): espera em pedaços de
 * ~1 ms por tick (nunca monta tudo de uma vez) e responde quando ficar pronto, ou {@code UNAVAILABLE} no prazo.
 *
 * <p>Resposta (sempre OK quando o item é válido e tem receita; a falta vai nos dados): {@code success},
 * {@code reason} ("", "missing_materials", "crafting_table_nearby", "craft_limit"), {@code item}, {@code count},
 * {@code crafted} ["id xN"] (o pedido), {@code intermediate} ["id xN"] (tábuas, gravetos...), {@code missing}
 * ["id xN" ou "crafting_table_nearby"], {@code table} (posição da mesa usada) e {@code needs_table}.
 */
final class PlayerTaskServerCraft implements PlayerTaskServerJob {
    static final String TABLE_RADIUS_LABEL = "4";
    static final int MAX_COUNT = 64;
    /** Fabricações (uma receita uma vez) por pedido, no máximo: o pior caso cabe folgado num tick. */
    private static final int MAX_CRAFTS = 320;
    /** O inventário mudou no meio: refaz o plano até isto. */
    private static final int MAX_REPLANS = 2;
    static final String MISSING_TABLE = "crafting_table_nearby";

    private final ServerLevel level;
    private final Item item;
    private final int count;

    PlayerTaskServerCraft(ServerLevel level, Item item, int count) {
        this.level = level;
        this.item = item;
        this.count = Math.max(1, Math.min(MAX_COUNT, count));
    }

    @Override
    public CommandResult step(ServerPlayer player, long deadlineNanos, boolean last) {
        if (!CompanionShared.recipesReady(this.level)) {
            return last ? Results.unavailable("recipes_not_ready: o índice de receitas ainda está montando") : null;
        }
        if (!CompanionShared.hasCraftingRecipe(this.level, this.item)) {
            return Results.invalid("no crafting recipe makes " + CompanionShared.id(this.item));
        }
        return this.craft(player);
    }

    private CommandResult craft(ServerPlayer player) {
        Map<String, Integer> crafted = new LinkedHashMap<>();
        Map<String, Integer> intermediate = new LinkedHashMap<>();
        Map<String, Integer> missing = new LinkedHashMap<>();
        String id = CompanionShared.id(this.item);
        BlockPos table = null;
        boolean needsTable = false;
        String reason = "";
        int crafts = 0;
        int replans = 0;
        outer:
        while (crafted.getOrDefault(id, 0) < this.count) {
            int need = this.count - crafted.getOrDefault(id, 0);
            CompanionShared.CraftPlan plan = CompanionShared.planCraft(this.level, player, this.item, need);
            if (!plan.ok()) {
                // Falta material (ou o plano passou do limite de nós/tempo do planejador: o próprio pedido em missing).
                missing.putAll(plan.missing());
                reason = "missing_materials";
                break;
            }
            if (plan.needsTable()) {
                needsTable = true;
                table = CompanionShared.findCraftingTable(this.level, player.blockPosition());
                if (table == null) {
                    // 3x3 sem mesa por perto: não fabrica nada (nem os intermediários); o host põe a mesa.
                    missing.clear();
                    missing.put(MISSING_TABLE, 1);
                    reason = MISSING_TABLE;
                    break;
                }
            }
            for (int s = 0; s < plan.steps(); s++) {
                for (int t = 0; t < plan.times(s); t++) {
                    if (++crafts > MAX_CRAFTS) {
                        reason = "craft_limit";
                        break outer;
                    }
                    ItemStack out = CompanionShared.craftOnce(this.level, player, plan, s);
                    if (out.isEmpty()) {
                        // O inventário mudou no meio (ou a receita depende de algo que o plano não previu): replaneja.
                        if (++replans > MAX_REPLANS) {
                            reason = "missing_materials";
                            break outer;
                        }
                        continue outer;
                    }
                    String outId = CompanionShared.id(out.getItem());
                    if (out.getItem() == this.item) {
                        crafted.merge(outId, out.getCount(), Integer::sum);
                    } else {
                        intermediate.merge(outId, out.getCount(), Integer::sum);
                    }
                }
            }
            if (crafted.getOrDefault(id, 0) < this.count && ++replans > MAX_REPLANS) {
                reason = "missing_materials";
                break;
            }
        }
        boolean success = crafted.getOrDefault(id, 0) >= this.count;
        CommandReply.Builder b = Results.reply()
                .setMessage(success ? "crafted" : "could not craft (" + reason + ")")
                .putData("success", ProtoValues.bool(success))
                .putData("reason", ProtoValues.str(success ? "" : reason))
                .putData("item", ProtoValues.str(id))
                .putData("count", ProtoValues.integer(this.count))
                .putData("crafted", ProtoValues.strList(CompanionShared.countList(crafted)))
                .putData("intermediate", ProtoValues.strList(CompanionShared.countList(intermediate)))
                .putData("missing", ProtoValues.strList(missingList(missing)))
                .putData("needs_table", ProtoValues.bool(needsTable))
                .putData("table_radius_m", ProtoValues.num(Capabilities.PLAYER_TASK_STATION_RADIUS));
        if (table != null) {
            b.putData("table", ProtoValues.vec3(new Vec3(table.getX(), table.getY(), table.getZ())));
        }
        return Results.ok(b.build());
    }

    /** "id xN" para itens; as faltas de estação ("crafting_table_nearby") vão sem quantidade. */
    static List<String> missingList(Map<String, Integer> missing) {
        Map<String, Integer> items = new LinkedHashMap<>();
        List<String> out = new ArrayList<>();
        for (Map.Entry<String, Integer> e : missing.entrySet()) {
            if (e.getKey().endsWith("_nearby")) {
                out.add(e.getKey());
            } else {
                items.put(e.getKey(), e.getValue());
            }
        }
        out.addAll(CompanionShared.countList(items));
        return out;
    }
}
