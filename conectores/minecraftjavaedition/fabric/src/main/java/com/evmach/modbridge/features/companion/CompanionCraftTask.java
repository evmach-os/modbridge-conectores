package com.evmach.modbridge.features.companion;

import com.evmach.modbridge.features.util.ProtoValues;
import com.evmach.modbridge.protocol.v1.Value;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import net.minecraft.core.BlockPos;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.phys.Vec3;

/**
 * Ação {@code craft} (protocolo 1.6): fabrica {@code count} unidades do item pelas receitas de bancada do jogo
 * com o que carrega, fabricando antes os intermediários (tábuas, gravetos...). Receita 3x3 usa uma mesa de
 * trabalho a até 4 blocos; sem mesa por perto, coloca a que carrega (ou fabrica uma, se der) e a RECOLHE no
 * fim. Faltou material: falha {@code missing_materials} com {@code missing} ("id xN").
 */
final class CompanionCraftTask extends CompanionTask {
    static final int MAX_COUNT = 64;
    static final double TABLE_RADIUS = 4.0;
    private static final double TABLE_REACH = 4.0;
    private static final int CRAFT_TICKS = 8;
    private static final int MAX_REPLANS = 2;
    /** Espera máxima pelo índice de receitas (montado em pedaços ao abrir o servidor ou após /reload). */
    private static final int INDEX_WAIT_TICKS = 20 * 30;

    private enum Phase { PLAN, CRAFT, GO_TABLE, PLACE_TABLE, PICKUP_TABLE }

    private final Item item;
    private final int count;
    private Phase phase = Phase.PLAN;
    private List<CompanionCrafting.Step> steps = List.of();
    private int stepIndex;
    private int timesDone;
    private int replans;
    private int indexWaits;
    private long nextCraft;
    private BlockPos table;
    /** A mesa em uso foi colocada por esta tarefa (ou por um place com pick_up_after): recolhe no fim. */
    private boolean tableOwned;
    private String tableUse = "none";
    private CompanionWalker walker;
    private CompanionDigger digger;
    private Result afterPickup;
    private final Map<String, Integer> crafted = new LinkedHashMap<>();
    private final Map<String, Integer> intermediate = new LinkedHashMap<>();
    private Map<String, Integer> missing = Map.of();

    CompanionCraftTask(CompanionEntity mob, CompanionController controller, Item item, int count) {
        super(mob, controller, "craft");
        this.item = item;
        this.count = Math.max(1, Math.min(MAX_COUNT, count));
    }

    @Override
    int timeoutTicks() {
        return (int) Math.min(20L * 300, 20L * 40 + 20L * 2 * this.count);
    }


    /** Quanto do item pedido já fabricou. */
    int craftedCount() {
        return this.crafted.getOrDefault(CompanionWork.id(this.item), 0);
    }

    @Override
    protected Result work(ServerLevel level, long now) {
        return switch (this.phase) {
            case PLAN -> this.tickPlan(level, now);
            case CRAFT -> this.tickCraft(level, now);
            case GO_TABLE -> this.tickGoTable(level, now);
            case PLACE_TABLE -> this.tickPlaceTable(level, now);
            case PICKUP_TABLE -> this.tickPickup(level, now);
        };
    }

    private Result tickPlan(ServerLevel level, long now) {
        if (!CompanionCrafting.ready(level)) {
            // Índice de receitas ainda montando: espera o próximo tick (cada espera adianta ~1 ms dele), sem travar.
            if (++this.indexWaits > INDEX_WAIT_TICKS) {
                return this.done(level, now, Result.fail("recipes_not_ready"));
            }
            return null;
        }
        Map<Item, Integer> inv = CompanionCrafting.inventory(this.mob);
        int need = this.count - this.craftedCount();
        if (need <= 0) {
            return this.done(level, now, Result.ok());
        }
        CompanionCrafting.Plan plan = CompanionCrafting.plan(level, inv, this.item, need, false);
        if (plan.ok() && plan.needsTable() && this.table == null && findTable(level, this.mob.blockPosition()) == null
                && inv.getOrDefault(Items.CRAFTING_TABLE, 0) <= 0) {
            // Sem mesa por perto nem na mochila: fabrica uma antes (é colocada e recolhida no fim).
            plan = CompanionCrafting.plan(level, inv, this.item, need, true);
        }
        if (!plan.ok()) {
            this.missing = plan.missing();
            Map<String, Value> extra = new LinkedHashMap<>();
            extra.put("missing", CompanionWork.countValue(plan.missing()));
            return this.done(level, now, Result.fail("missing_materials", extra));
        }
        this.steps = plan.steps();
        this.stepIndex = 0;
        this.timesDone = 0;
        this.nextCraft = now + CRAFT_TICKS;
        this.phase = Phase.CRAFT;
        return null;
    }

    private Result tickCraft(ServerLevel level, long now) {
        if (this.stepIndex >= this.steps.size()) {
            return this.done(level, now, this.craftedCount() >= this.count ? Result.ok() : Result.fail("missing_materials"));
        }
        CompanionCrafting.Step s = this.steps.get(this.stepIndex);
        if (s.recipe().needsTable()) {
            if (this.table == null || !level.getBlockState(this.table).is(Blocks.CRAFTING_TABLE)) {
                this.table = findTable(level, this.mob.blockPosition());
                this.tableOwned = this.table != null && this.controller.takeTemporary(this.table);
                if (this.tableOwned) {
                    this.tableUse = "temporary";
                    // Ele a pôs (place com pick_up_after): nesta tarefa é dele, pode recolher (bloco do jogador, não).
                    this.mob.breakRules().markOwn(this.table, level.getBlockState(this.table).getBlock());
                } else if (this.table != null) {
                    this.tableUse = "near";
                }
            }
            if (this.table == null) {
                if (CompanionWork.count(this.mob, Items.CRAFTING_TABLE) > 0) {
                    this.phase = Phase.PLACE_TABLE;
                    return null;
                }
                return this.replan(level, now);
            }
            Vec3 c = Vec3.atCenterOf(this.table);
            this.mob.getLookControl().setLookAt(c.x, c.y, c.z);
            if (this.mob.getEyePosition().distanceTo(c) > TABLE_REACH) {
                this.walker = new CompanionWalker(this.mob).to(this.table, 2.0, now);
                this.phase = Phase.GO_TABLE;
                return null;
            }
        }
        if (now < this.nextCraft) {
            return null;
        }
        // Etapas: "preparando" (intermediários: tábuas, gravetos...), "mesa" (ao colocar) e "fabricando" (o pedido).
        if (s.recipe().result() == this.item) {
            this.step("fabricando", "Fabricando " + this.count + "x " + CompanionWork.id(this.item),
                    (double) this.craftedCount() / this.count);
        } else {
            this.step("preparando", "Fabricando o que precisa antes (tábuas, gravetos...)", 0.0);
        }
        ItemStack out = CompanionCrafting.craftOnce(level, this.mob, s.recipe());
        if (out.isEmpty()) {
            return this.replan(level, now);
        }
        String id = CompanionEvents.itemId(out);
        if (out.getItem() == this.item) {
            this.crafted.merge(id, out.getCount(), Integer::sum);
        } else {
            this.intermediate.merge(id, out.getCount(), Integer::sum);
        }
        this.controller.playAuto("attack", CompanionEntity.MODE_ONCE, 0);
        this.nextCraft = now + CRAFT_TICKS;
        if (++this.timesDone >= s.times()) {
            this.stepIndex++;
            this.timesDone = 0;
        }
        return null;
    }

    /** O inventário mudou no meio (alguém tirou um item): refaz o plano algumas vezes. */
    private Result replan(ServerLevel level, long now) {
        if (++this.replans > MAX_REPLANS) {
            return this.done(level, now, Result.fail("missing_materials"));
        }
        this.phase = Phase.PLAN;
        return null;
    }

    private Result tickGoTable(ServerLevel level, long now) {
        if (this.table == null || !level.getBlockState(this.table).is(Blocks.CRAFTING_TABLE)) {
            this.walker.stop();
            this.table = null;
            this.phase = Phase.CRAFT;
            return null;
        }
        if (this.mob.getEyePosition().distanceTo(Vec3.atCenterOf(this.table)) <= TABLE_REACH) {
            this.walker.stop();
            this.phase = Phase.CRAFT;
            return null;
        }
        if (this.walker.tick(level, now) == CompanionWalker.Status.FAILED) {
            return this.done(level, now, Result.fail("unreachable"));
        }
        return null;
    }

    private Result tickPlaceTable(ServerLevel level, long now) {
        BlockPos spot = CompanionWork.placeSpotNear(level, this.mob);
        if (spot == null) {
            return this.done(level, now, Result.fail("no_space_for_table"));
        }
        Vec3 c = Vec3.atCenterOf(spot);
        this.mob.getLookControl().setLookAt(c.x, c.y, c.z);
        if (!CompanionWork.placeBlock(level, this.mob, Items.CRAFTING_TABLE, spot, this.mob.getDirection())) {
            return this.done(level, now, Result.fail("cannot_place_table"));
        }
        this.controller.playAuto("give", CompanionEntity.MODE_ONCE, 0);
        this.table = spot;
        this.tableOwned = true;
        this.tableUse = "placed";
        this.nextCraft = now + CRAFT_TICKS;
        this.step("mesa", "Coloquei a mesa de trabalho", -1.0);
        this.phase = Phase.CRAFT;
        return null;
    }

    /** Termina; se a mesa é dele, antes a recolhe (quebrando, como o jogador). */
    private Result done(ServerLevel level, long now, Result result) {
        if (this.tableOwned && this.table != null && level.getBlockState(this.table).is(Blocks.CRAFTING_TABLE)) {
            this.afterPickup = result;
            this.digger = new CompanionDigger(this.mob, this.controller);
            if (this.mob.getEyePosition().distanceTo(Vec3.atCenterOf(this.table)) > 4.5) {
                this.walker = new CompanionWalker(this.mob).to(this.table, 2.0, now);
            } else {
                this.walker = null;
                this.digger.start(level, this.table, false, false, s -> s.is(Items.CRAFTING_TABLE), now);
            }
            this.phase = Phase.PICKUP_TABLE;
            return null;
        }
        return result;
    }

    private Result tickPickup(ServerLevel level, long now) {
        if (this.walker != null) {
            CompanionWalker.Status s = this.walker.tick(level, now);
            boolean near = this.mob.getEyePosition().distanceTo(Vec3.atCenterOf(this.table)) <= 4.5;
            if (!near && s != CompanionWalker.Status.FAILED) {
                return null;
            }
            this.walker.stop();
            this.walker = null;
            if (!near) {
                this.tableOwned = false; // não alcança: deixa a mesa lá
                return this.afterPickup;
            }
            this.digger.start(level, this.table, false, false, s2 -> s2.is(Items.CRAFTING_TABLE), now);
        }
        CompanionDigger.Status s = this.digger.tick(level, now);
        if (s == CompanionDigger.Status.RUNNING) {
            return null;
        }
        this.tableOwned = false;
        if (s == CompanionDigger.Status.DONE && this.digger.collected().getOrDefault("minecraft:crafting_table", 0) <= 0
                && level.getBlockState(this.table).isAir()) {
            // O drop não veio para a mochila (caiu longe?): recolhe o que estiver no chão perto.
            CompanionWork.collectDrops(level, this.mob, Vec3.atCenterOf(this.table), 4.0,
                    st -> st.is(Items.CRAFTING_TABLE), new LinkedHashMap<>());
        }
        return this.afterPickup;
    }

    @Override
    protected void interruptWork(ServerLevel level) {
        if (this.digger != null) {
            this.digger.cancel(level);
        }
        if (this.walker != null) {
            this.walker.stop();
        }
    }

    @Override
    protected void cleanup(ServerLevel level) {
        // Interrompida com a mesa dele ainda no chão: recolhe na hora se estiver perto; senão fica lá.
        if (this.tableOwned && this.table != null && level.getBlockState(this.table).is(Blocks.CRAFTING_TABLE)
                && this.mob.position().distanceTo(Vec3.atCenterOf(this.table)) <= 6.0) {
            level.destroyBlock(this.table, false, this.mob);
            CompanionWork.store(level, this.mob, new ItemStack(Items.CRAFTING_TABLE));
        }
        this.tableOwned = false;
        this.mob.restoreWeapon();
    }

    @Override
    protected Map<String, Value> data() {
        Map<String, Value> d = new LinkedHashMap<>();
        d.put("item", ProtoValues.str(CompanionWork.id(this.item)));
        d.put("count", ProtoValues.integer(this.count));
        d.put("crafted", ProtoValues.str(CompanionWork.id(this.item) + " x" + this.craftedCount()));
        if (!this.intermediate.isEmpty()) {
            d.put("intermediate", CompanionWork.countValue(this.intermediate));
        }
        d.put("table", ProtoValues.str(this.tableUse));
        if (!this.missing.isEmpty()) {
            d.put("missing", CompanionWork.countValue(this.missing));
        }
        return d;
    }

    /** Mesa de trabalho mais próxima a até {@link #TABLE_RADIUS} blocos de {@code from} (null se nenhuma). */
    static BlockPos findTable(ServerLevel level, BlockPos from) {
        int r = (int) Math.ceil(TABLE_RADIUS);
        BlockPos best = null;
        double bestD = TABLE_RADIUS * TABLE_RADIUS + 0.01;
        BlockPos.MutableBlockPos p = new BlockPos.MutableBlockPos();
        for (int dx = -r; dx <= r; dx++) {
            for (int dy = -2; dy <= 3; dy++) {
                for (int dz = -r; dz <= r; dz++) {
                    p.set(from.getX() + dx, from.getY() + dy, from.getZ() + dz);
                    double d = p.distSqr(from);
                    if (d <= bestD && level.getBlockState(p).is(Blocks.CRAFTING_TABLE)) {
                        best = p.immutable();
                        bestD = d;
                    }
                }
            }
        }
        return best;
    }
}
