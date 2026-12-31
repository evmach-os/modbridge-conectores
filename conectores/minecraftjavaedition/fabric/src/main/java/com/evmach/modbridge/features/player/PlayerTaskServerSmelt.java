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
import java.util.UUID;
import java.util.function.Consumer;
import java.util.function.Predicate;
import net.minecraft.core.BlockPos;
import net.minecraft.core.registries.Registries;
import net.minecraft.resources.Identifier;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.tags.TagKey;
import net.minecraft.util.Prediction;
import net.minecraft.world.entity.player.Inventory;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.crafting.AbstractCookingRecipe;
import net.minecraft.world.item.crafting.RecipeManager;
import net.minecraft.world.item.crafting.RecipeType;
import net.minecraft.world.item.crafting.SingleRecipeInput;
import net.minecraft.world.level.block.AbstractFurnaceBlock;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.entity.AbstractFurnaceBlockEntity;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.phys.Vec3;

/**
 * Ação {@code smelt} (protocolo 1.7): usa uma fornalha (ou alto-forno/defumador, se a receita for do tipo deles) a até
 * {@value #RADIUS_LABEL} blocos do jogador, como ele faria: põe o item e o combustível da mochila (carvão, carvão
 * vegetal, tábuas, troncos — só o que o jogo aceita como combustível), espera fundir e põe o resultado no inventário
 * dele (com a experiência da fornalha, como ao tirar pela tela). A fornalha trabalha sozinha (é o bloco do jogo); a
 * tarefa confere a cada {@value #CHECK_INTERVAL} ticks: recolhe o que saiu (só com o jogador a até
 * {@value #COLLECT_RANGE_LABEL} m), completa a entrada e o combustível quando vagam e avisa o andamento.
 *
 * <p>Sem fornalha por perto: {@code missing} = ["furnace_nearby"]. Sem o item: {@code missing} ["id xN"]. Sem
 * combustível que cubra a quantidade: {@code missing} ["minecraft:coal xN"]. Fornalha ocupada com outra coisa:
 * {@code reason} "furnace_busy". Em todos esses casos nada é mexido e a resposta sai na hora.
 *
 * <p>Aceita, a resposta sai quando a fornalha termina ou no prazo do comando (com {@code done} false, ainda
 * fundindo); o fim sempre chega por {@code player.task_finished} ({@code action} "smelt"), e o andamento por
 * {@code player.task_progress} (etapas "fundindo", "sem_combustivel", "longe_da_fornalha"). O {@code stop} cancela:
 * devolve ao jogador (se perto) a entrada que ainda não fundiu e o que já saiu.
 */
final class PlayerTaskServerSmelt {
    static final String RADIUS_LABEL = "4";
    static final String COLLECT_RANGE_LABEL = "8";
    static final int MAX_COUNT = 64;
    static final String MISSING_FURNACE = "furnace_nearby";
    private static final double COLLECT_RANGE = 8.0;
    private static final int CHECK_INTERVAL = 4;
    /** Parada (apagada, sem combustível para pôr) por isto: desiste com missing_fuel. */
    private static final int STALL_TICKS = 20 * 20;
    private static final int SLOT_INPUT = 0;
    private static final int SLOT_FUEL = 1;
    private static final int SLOT_RESULT = 2;

    private static final TagKey<Item> PLANKS = TagKey.create(Registries.ITEM, Identifier.withDefaultNamespace("planks"));
    private static final TagKey<Item> LOGS = TagKey.create(Registries.ITEM, Identifier.withDefaultNamespace("logs"));

    /** Início: ou a resposta imediata (faltou algo, nada foi mexido), ou a tarefa em andamento. */
    record Start(CommandResult reply, PlayerTaskServerSmelt task) {
    }

    private final UUID playerId;
    private final ServerLevel level;
    private final BlockPos furnace;
    private final Block furnaceBlock;
    private final Item input;
    private final Item output;
    private final int count;
    private final int cookTicks;
    private final long startTick;
    private final long timeoutTicks;
    /** Já havia na saída (do mesmo resultado) antes de começar: não conta como fundido agora. */
    private final int preOutput;
    /** Já havia na entrada (o mesmo item) antes de começar: funde antes dos nossos e não conta como nosso. */
    private final int preInput;
    private int inserted;
    private int collected;
    private int produced;
    private final Map<String, Integer> fuel = new LinkedHashMap<>();
    private String step = "";
    private long stalledSince = -1L;
    private long nextCheck;
    private boolean finished;
    private Consumer<CommandResult> replier;
    private long replyDeadlineNanos;

    private PlayerTaskServerSmelt(ServerPlayer player, ServerLevel level, BlockPos furnace, Block furnaceBlock, Item input,
                                  Item output, int count, int cookTicks, int preOutput, int preInput) {
        this.playerId = player.getUUID();
        this.level = level;
        this.furnace = furnace.immutable();
        this.furnaceBlock = furnaceBlock;
        this.input = input;
        this.output = output;
        this.count = count;
        this.cookTicks = Math.max(1, cookTicks);
        this.startTick = level.getGameTime();
        this.preOutput = preOutput;
        this.preInput = preInput;
        this.timeoutTicks = (long) (this.count + preInput) * this.cookTicks * 3L + 20L * 30;
    }

    // ================================================================== começo

    /** Confere tudo e, se dá, põe o item e o combustível na fornalha (só então a tarefa existe). */
    static Start start(ServerLevel level, ServerPlayer player, String rawItem, int requested) {
        Item item = CompanionShared.item(rawItem);
        if (item == null) {
            return new Start(Results.invalid("smelt.item: unknown item '" + rawItem + "'"), null);
        }
        String id = CompanionShared.id(item);
        int count = requested <= 0 ? 1 : Math.min(requested, MAX_COUNT);
        ItemStack probe = new ItemStack(item);
        if (cooking(level, Blocks.FURNACE, probe) == null && cooking(level, Blocks.BLAST_FURNACE, probe) == null
                && cooking(level, Blocks.SMOKER, probe) == null) {
            return new Start(Results.invalid("nothing to smelt: " + id + " has no furnace recipe"), null);
        }
        // A fornalha mais perto (a até 4 blocos) que funde este item e não está ocupada com outra coisa.
        BlockPos from = player.blockPosition();
        int r = (int) Math.ceil(Capabilities.PLAYER_TASK_STATION_RADIUS);
        double limit = Capabilities.PLAYER_TASK_STATION_RADIUS * Capabilities.PLAYER_TASK_STATION_RADIUS + 0.01;
        BlockPos best = null;
        AbstractCookingRecipe bestRecipe = null;
        double bestD = Double.MAX_VALUE;
        boolean sawBusy = false;
        BlockPos.MutableBlockPos p = new BlockPos.MutableBlockPos();
        for (int dx = -r; dx <= r; dx++) {
            for (int dy = -2; dy <= 3; dy++) {
                for (int dz = -r; dz <= r; dz++) {
                    p.set(from.getX() + dx, from.getY() + dy, from.getZ() + dz);
                    double d = p.distSqr(from);
                    if (d > limit || d >= bestD) {
                        continue;
                    }
                    BlockState state = level.getBlockState(p);
                    Block block = state.getBlock();
                    if (block != Blocks.FURNACE && block != Blocks.BLAST_FURNACE && block != Blocks.SMOKER) {
                        continue;
                    }
                    AbstractCookingRecipe recipe = cooking(level, block, probe);
                    if (recipe == null || !(level.getBlockEntity(p) instanceof AbstractFurnaceBlockEntity be)) {
                        continue;
                    }
                    ItemStack out = recipe.assemble(new SingleRecipeInput(probe));
                    if (busy(be, item, out.getItem())) {
                        sawBusy = true;
                        continue;
                    }
                    best = p.immutable();
                    bestRecipe = recipe;
                    bestD = d;
                }
            }
        }
        if (best == null) {
            String reason = sawBusy ? "furnace_busy" : MISSING_FURNACE;
            return new Start(Results.ok(failure(id, count, reason,
                    sawBusy ? List.of() : List.of(MISSING_FURNACE)).build()), null);
        }
        AbstractFurnaceBlockEntity be = (AbstractFurnaceBlockEntity) level.getBlockEntity(best);
        Item output = bestRecipe.assemble(new SingleRecipeInput(probe)).getItem();
        // O item na mochila.
        int have = countItem(player, s -> s.is(item));
        if (have < count) {
            return new Start(Results.ok(failure(id, count, "missing_materials",
                    List.of(id + " x" + (count - have))).build()), null);
        }
        // Combustível: o que já está na fornalha cobre parte; o resto sai da mochila (carvão, carvão vegetal, tábuas,
        // troncos), conferindo a quantidade toda antes de mexer em qualquer coisa.
        ItemStack inSlot = be.getItem(SLOT_INPUT);
        int toCook = count + (inSlot.is(item) ? inSlot.getCount() : 0);
        double covered = coverage(be.getItem(SLOT_FUEL));
        double available = 0.0;
        for (Item f : fuelOrder(player, be)) {
            available += countItem(player, s -> s.is(f)) * itemsPerFuel(new ItemStack(f));
        }
        if (covered + available + 1.0E-6 < toCook) {
            int coal = (int) Math.ceil((toCook - covered - available) / 8.0);
            return new Start(Results.ok(failure(id, count, "missing_fuel",
                    List.of(CompanionShared.id(Items.COAL) + " x" + Math.max(1, coal))).build()), null);
        }
        int preOutput = be.getItem(SLOT_RESULT).is(output) ? be.getItem(SLOT_RESULT).getCount() : 0;
        int preInput = inSlot.is(item) ? inSlot.getCount() : 0;
        PlayerTaskServerSmelt task = new PlayerTaskServerSmelt(player, level, best, level.getBlockState(best).getBlock(),
                item, output, count, bestRecipe.cookingTime(), preOutput, preInput);
        task.topUpInput(player, be);
        task.topUpFuel(player, be, toCook - covered);
        be.setChanged();
        task.step(player, "fundindo", "Fundindo " + count + "x " + id + " em " + CompanionShared.id(task.furnaceBlock), 0.0);
        return new Start(null, task);
    }

    /** A fornalha tem outra coisa na entrada ou na saída (não é dele mexer). */
    private static boolean busy(AbstractFurnaceBlockEntity be, Item input, Item output) {
        ItemStack in = be.getItem(SLOT_INPUT);
        ItemStack out = be.getItem(SLOT_RESULT);
        return !in.isEmpty() && !in.is(input) || !out.isEmpty() && !out.is(output);
    }

    /** Receita do tipo da fornalha para a pilha, ou null. */
    static AbstractCookingRecipe cooking(ServerLevel level, Block block, ItemStack stack) {
        RecipeManager rm = level.recipeAccess();
        SingleRecipeInput in = new SingleRecipeInput(stack);
        if (block == Blocks.BLAST_FURNACE) {
            return rm.getRecipeFor(RecipeType.BLASTING, in, level).map(h -> (AbstractCookingRecipe) h.value()).orElse(null);
        }
        if (block == Blocks.SMOKER) {
            return rm.getRecipeFor(RecipeType.SMOKING, in, level).map(h -> (AbstractCookingRecipe) h.value()).orElse(null);
        }
        return rm.getRecipeFor(RecipeType.SMELTING, in, level).map(h -> (AbstractCookingRecipe) h.value()).orElse(null);
    }

    // ================================================================== andamento

    /** Prazo da resposta adiada (a resposta sai no fim ou nesse prazo, ainda fundindo). */
    void replyLater(Consumer<CommandResult> replier, long deadlineNanos) {
        this.replier = replier;
        this.replyDeadlineNanos = deadlineNanos;
    }

    boolean finished() {
        return this.finished;
    }

    /** Resposta de "aceito" (quando não há resposta adiada). */
    CommandResult acceptedReply() {
        return Results.ok(this.data(false).setMessage("smelting").build());
    }

    /** Um tick do servidor; true quando terminou. */
    boolean tick(MinecraftServer server) {
        if (this.finished) {
            return true;
        }
        if (this.replier != null && System.nanoTime() >= this.replyDeadlineNanos) {
            // Prazo do comando: responde "ainda fundindo"; o fim vem pelo evento.
            this.reply(this.data(false).setMessage("still smelting; the end comes with player.task_finished").build());
        }
        long now = this.level.getGameTime();
        if (now < this.nextCheck) {
            return false;
        }
        this.nextCheck = now + CHECK_INTERVAL;
        ServerPlayer player = server.getPlayerList().getPlayer(this.playerId);
        if (player == null || player.hasDisconnected()) {
            this.finish(null, false, "player_gone");
            return true;
        }
        if (!(this.level.getBlockEntity(this.furnace) instanceof AbstractFurnaceBlockEntity be)
                || this.level.getBlockState(this.furnace).getBlock() != this.furnaceBlock) {
            this.finish(player, false, "furnace_gone");
            return true;
        }
        boolean near = player.isAlive() && player.level() == this.level
                && player.position().distanceTo(Vec3.atCenterOf(this.furnace)) <= COLLECT_RANGE;
        ItemStack out = be.getItem(SLOT_RESULT);
        int outNow = out.is(this.output) ? out.getCount() : 0;
        int before = this.produced;
        this.produced = Math.max(this.produced, this.collected + outNow - this.preOutput);
        if (near) {
            this.collect(player, be);
            this.topUpInput(player, be);
        }
        ItemStack in = be.getItem(SLOT_INPUT);
        // O que ainda falta pôr só conta se ele ainda tem o item (pode ter gastado/largado no meio).
        int toInsert = this.count - this.inserted;
        if (toInsert > 0 && countItem(player, s -> s.is(this.input)) <= 0) {
            toInsert = 0;
        }
        int inputLeft = (in.is(this.input) ? in.getCount() : 0) + toInsert;
        boolean lit = this.lit();
        if (this.ours() >= this.count) {
            if (near || outNow <= 0) {
                this.finish(player, true, "");
                return true;
            }
            this.step(player, "longe_da_fornalha", "Pronto na fornalha; volte para perto dela para recolher", 1.0);
        } else if (!lit && be.getItem(SLOT_FUEL).isEmpty() && inputLeft > 0) {
            double need = inputLeft;
            if (!near || !this.topUpFuel(player, be, need)) {
                if (this.stalledSince < 0L) {
                    this.stalledSince = now;
                }
                this.step(player, "sem_combustivel", near ? "A fornalha apagou e não há combustível na mochila"
                        : "A fornalha apagou; volte para perto dela para pôr combustível", this.fraction());
                if (now - this.stalledSince > STALL_TICKS) {
                    this.finish(player, false, near ? "missing_fuel" : "too_far");
                    return true;
                }
            } else {
                this.stalledSince = -1L;
            }
        } else if (!lit && inputLeft <= 0 && outNow <= 0) {
            // Nada mais a fundir e menos que o pedido: alguém tirou a entrada/saída, ou o jogador gastou o item.
            this.finish(player, false, this.inserted < this.count ? "missing_materials" : "interrupted");
            return true;
        } else {
            this.stalledSince = -1L;
            if (outNow > 0 && !near) {
                this.step(player, "longe_da_fornalha", "Fundindo; volte para perto da fornalha para recolher", this.fraction());
            } else {
                this.step(player, "fundindo", "Fundindo: " + this.ours() + "/" + this.count + " "
                        + CompanionShared.id(this.output), this.fraction());
            }
        }
        if (this.produced > before) {
            PlayerTaskServerEvents.progress(player, "smelt", "fundindo", "Fundido: " + this.ours()
                    + "/" + this.count + " " + CompanionShared.id(this.output), this.fraction());
        }
        if (now - this.startTick > this.timeoutTicks) {
            this.finish(player, false, "timeout");
            return true;
        }
        return false;
    }

    /** Stop: devolve (se perto) a entrada que ainda não fundiu e o que saiu; o combustível fica. */
    void cancel(MinecraftServer server, String reason) {
        if (this.finished) {
            return;
        }
        ServerPlayer player = server.getPlayerList().getPlayer(this.playerId);
        if (player != null && player.isAlive() && player.level() == this.level
                && player.position().distanceTo(Vec3.atCenterOf(this.furnace)) <= COLLECT_RANGE
                && this.level.getBlockEntity(this.furnace) instanceof AbstractFurnaceBlockEntity be) {
            this.collect(player, be);
            ItemStack in = be.getItem(SLOT_INPUT);
            if (in.is(this.input)) {
                int back = Math.min(in.getCount(), this.inserted);
                if (back > 0) {
                    ItemStack taken = be.removeItem(SLOT_INPUT, back);
                    player.getInventory().placeItemBackInInventory(taken, Prediction.SERVER_ONLY);
                }
            }
            be.setChanged();
        }
        this.finish(player, false, reason);
    }

    // ================================================================== fornalha

    /** Tira a saída (o nosso resultado) para o inventário, com a experiência e a estatística de "fabricado". */
    private void collect(ServerPlayer player, AbstractFurnaceBlockEntity be) {
        ItemStack out = be.getItem(SLOT_RESULT);
        if (out.isEmpty() || !out.is(this.output)) {
            return;
        }
        ItemStack taken = be.removeItem(SLOT_RESULT, out.getCount());
        if (taken.isEmpty()) {
            return;
        }
        this.collected += taken.getCount();
        taken.onCraftedBy(player, taken.getCount());
        be.awardUsedRecipesAndPopExperience(player);
        player.getInventory().placeItemBackInInventory(taken, Prediction.SERVER_ONLY);
        be.setChanged();
    }

    /** Completa a entrada com o item da mochila, até a pilha (o que falta pôr). */
    private void topUpInput(ServerPlayer player, AbstractFurnaceBlockEntity be) {
        int left = this.count - this.inserted;
        if (left <= 0) {
            return;
        }
        ItemStack in = be.getItem(SLOT_INPUT);
        int room;
        if (in.isEmpty()) {
            room = new ItemStack(this.input).getMaxStackSize();
        } else if (in.is(this.input)) {
            room = in.getMaxStackSize() - in.getCount();
        } else {
            return;
        }
        int n = Math.min(left, room);
        if (n <= 0) {
            return;
        }
        int got = takeItem(player, s -> s.is(this.input), n);
        if (got <= 0) {
            return;
        }
        if (in.isEmpty()) {
            be.setItem(SLOT_INPUT, new ItemStack(this.input, got));
        } else {
            ItemStack grown = in.copy();
            grown.grow(got);
            be.setItem(SLOT_INPUT, grown);
        }
        this.inserted += got;
        be.setChanged();
    }

    /**
     * Põe combustível da mochila (na ordem carvão, carvão vegetal, tábuas, troncos) para cobrir {@code items} itens;
     * só um tipo cabe no espaço do combustível. true se pôs algo.
     */
    private boolean topUpFuel(ServerPlayer player, AbstractFurnaceBlockEntity be, double items) {
        if (items <= 0.0) {
            return false;
        }
        ItemStack slot = be.getItem(SLOT_FUEL);
        for (Item f : fuelOrder(player, be)) {
            if (!slot.isEmpty() && !slot.is(f)) {
                continue;
            }
            ItemStack sample = new ItemStack(f);
            int room = slot.isEmpty() ? sample.getMaxStackSize() : slot.getMaxStackSize() - slot.getCount();
            int want = (int) Math.ceil(items / itemsPerFuel(sample));
            int n = Math.min(room, want);
            if (n <= 0) {
                continue;
            }
            int got = takeItem(player, s -> s.is(f), n);
            if (got <= 0) {
                continue;
            }
            if (slot.isEmpty()) {
                be.setItem(SLOT_FUEL, new ItemStack(f, got));
            } else {
                ItemStack grown = slot.copy();
                grown.grow(got);
                be.setItem(SLOT_FUEL, grown);
            }
            this.fuel.merge(CompanionShared.id(f), got, Integer::sum);
            be.setChanged();
            return true;
        }
        return false;
    }

    private boolean lit() {
        BlockState s = this.level.getBlockState(this.furnace);
        return s.hasProperty(AbstractFurnaceBlock.LIT) && s.getValue(AbstractFurnaceBlock.LIT);
    }

    // ================================================================== combustível

    /** Tipos de combustível que o jogador tem, na ordem carvão, carvão vegetal, tábuas, troncos (aceitos pela fornalha). */
    private static List<Item> fuelOrder(ServerPlayer player, AbstractFurnaceBlockEntity be) {
        List<Item> out = new ArrayList<>();
        for (Item i : new Item[]{Items.COAL, Items.CHARCOAL}) {
            if (countItem(player, s -> s.is(i)) > 0 && be.canPlaceItem(SLOT_FUEL, new ItemStack(i))) {
                out.add(i);
            }
        }
        for (TagKey<Item> tag : List.of(PLANKS, LOGS)) {
            Inventory inv = player.getInventory();
            for (int slot : slots(inv)) {
                ItemStack s = inv.getItem(slot);
                if (!s.isEmpty() && s.is(tag) && !out.contains(s.getItem()) && be.canPlaceItem(SLOT_FUEL, s)) {
                    out.add(s.getItem());
                }
            }
        }
        return out;
    }

    /** Itens que um combustível funde (fornalha comum: carvão 8; tábua e tronco 1,5; o resto, 1 por segurança). */
    static double itemsPerFuel(ItemStack fuel) {
        if (fuel.is(Items.COAL) || fuel.is(Items.CHARCOAL)) {
            return 8.0;
        }
        if (fuel.is(PLANKS) || fuel.is(LOGS)) {
            return 1.5;
        }
        return 1.0;
    }

    /** Itens que o combustível já no espaço da fornalha cobre. */
    private static double coverage(ItemStack slot) {
        return slot.isEmpty() ? 0.0 : slot.getCount() * itemsPerFuel(slot);
    }

    // ================================================================== inventário do jogador

    /** Slots do inventário principal (barra inclusive) e a mão secundária. */
    private static int[] slots(Inventory inv) {
        int main = inv.getNonEquipmentItems().size();
        int[] out = new int[main + 1];
        for (int i = 0; i < main; i++) {
            out[i] = i;
        }
        out[main] = Inventory.SLOT_OFFHAND;
        return out;
    }

    static int countItem(ServerPlayer player, Predicate<ItemStack> test) {
        Inventory inv = player.getInventory();
        int n = 0;
        for (int slot : slots(inv)) {
            ItemStack s = inv.getItem(slot);
            if (!s.isEmpty() && test.test(s)) {
                n += s.getCount();
            }
        }
        return n;
    }

    /** Tira até {@code n} itens que passam no teste (a mochila antes da barra e da mão secundária); devolve quantos. */
    private static int takeItem(ServerPlayer player, Predicate<ItemStack> test, int n) {
        Inventory inv = player.getInventory();
        int[] order = slots(inv);
        int left = n;
        // Mochila (9..35) primeiro, depois a barra (0..8) e a mão secundária: mexe menos no que ele segura.
        for (int pass = 0; pass < 2 && left > 0; pass++) {
            for (int slot : order) {
                boolean hotbar = slot < Inventory.getSelectionSize() || slot == Inventory.SLOT_OFFHAND;
                if (hotbar != (pass == 1) || left <= 0) {
                    continue;
                }
                ItemStack s = inv.getItem(slot);
                if (!s.isEmpty() && test.test(s)) {
                    ItemStack got = inv.removeItem(slot, Math.min(left, s.getCount()));
                    left -= got.getCount();
                }
            }
        }
        return n - left;
    }

    // ================================================================== fim

    /** Fundidos que são do pedido (o que já estava na entrada funde antes e não conta), até {@code count}. */
    private int ours() {
        return Math.max(0, Math.min(this.count, this.produced - this.preInput));
    }

    private double fraction() {
        return Math.min(1.0, (double) this.ours() / this.count);
    }

    private void step(ServerPlayer player, String step, String detail, double progress) {
        if (!step.equals(this.step)) {
            this.step = step;
            if (player != null) {
                PlayerTaskServerEvents.progress(player, "smelt", step, detail, progress);
            }
        }
    }

    private void finish(ServerPlayer player, boolean success, String reason) {
        if (this.finished) {
            return;
        }
        this.finished = true;
        CommandReply.Builder data = this.data(true);
        data.putData("success", ProtoValues.bool(success)).putData("reason", ProtoValues.str(reason));
        if ("missing_fuel".equals(reason)) {
            data.putData("missing", ProtoValues.strList(List.of(CompanionShared.id(Items.COAL) + " x1")));
        }
        CommandReply reply = data.setMessage(success ? "smelted" : "smelt ended: " + reason).build();
        if (player != null) {
            PlayerTaskServerEvents.finished(player, "smelt", success, reason, reply.getDataMap());
        }
        this.reply(reply);
    }

    private void reply(CommandReply reply) {
        Consumer<CommandResult> r = this.replier;
        this.replier = null;
        if (r != null) {
            r.accept(Results.ok(reply));
        }
    }

    /** Dados da resposta/evento. */
    private CommandReply.Builder data(boolean done) {
        Map<String, Integer> crafted = new LinkedHashMap<>();
        int n = this.ours();
        if (n > 0) {
            crafted.put(CompanionShared.id(this.output), n);
        }
        CommandReply.Builder b = Results.reply()
                .putData("accepted", ProtoValues.bool(true))
                .putData("done", ProtoValues.bool(done))
                .putData("item", ProtoValues.str(CompanionShared.id(this.input)))
                .putData("output", ProtoValues.str(CompanionShared.id(this.output)))
                .putData("count", ProtoValues.integer(this.count))
                .putData("crafted", ProtoValues.strList(CompanionShared.countList(crafted)))
                .putData("collected", ProtoValues.integer(this.collected))
                .putData("missing", ProtoValues.strList(List.of()))
                .putData("fuel", ProtoValues.strList(CompanionShared.countList(this.fuel)))
                .putData("furnace", ProtoValues.vec3(new Vec3(this.furnace.getX(), this.furnace.getY(), this.furnace.getZ())))
                .putData("furnace_block", ProtoValues.str(CompanionShared.id(this.furnaceBlock)))
                .putData("cook_time_s", ProtoValues.num(this.cookTicks / 20.0))
                .putData("step", ProtoValues.str(this.step));
        if (!done) {
            b.putData("estimated_s", ProtoValues.num(Math.max(0, this.count - this.ours()) * this.cookTicks / 20.0));
        }
        return b;
    }

    /** Resposta de falta (nada mexido): {@code success} false, {@code reason} e {@code missing}. */
    private static CommandReply.Builder failure(String item, int count, String reason, List<String> missing) {
        return Results.reply()
                .setMessage("cannot smelt: " + reason)
                .putData("accepted", ProtoValues.bool(false))
                .putData("done", ProtoValues.bool(true))
                .putData("success", ProtoValues.bool(false))
                .putData("reason", ProtoValues.str(reason))
                .putData("item", ProtoValues.str(item))
                .putData("count", ProtoValues.integer(count))
                .putData("crafted", ProtoValues.strList(List.of()))
                .putData("missing", ProtoValues.strList(missing))
                .putData("furnace_radius_m", ProtoValues.num(Capabilities.PLAYER_TASK_STATION_RADIUS));
    }

}
