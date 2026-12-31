package com.evmach.modbridge.features.companion;

import com.evmach.modbridge.features.util.ProtoValues;
import com.evmach.modbridge.protocol.v1.Value;
import java.util.LinkedHashMap;
import java.util.Locale;
import java.util.Map;
import net.minecraft.core.BlockPos;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.tags.ItemTags;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.crafting.RecipeType;
import net.minecraft.world.item.crafting.SingleRecipeInput;
import net.minecraft.world.level.block.AbstractFurnaceBlock;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.entity.AbstractFurnaceBlockEntity;
import net.minecraft.world.phys.Vec3;

/**
 * Ação {@code craft} com {@code station = "furnace"} (complemento do protocolo 1.9): funde {@code count} unidades do item
 * pedido (o RESULTADO: {@code iron_ingot}) com o que ele carrega, numa fornalha VAZIA a até 4 blocos; sem uma, coloca a
 * que carrega e a recolhe no fim. Combustível: carvão, carvão vegetal, tábuas e troncos que carregar. Só executa: juntar
 * o minério, a fornalha e o combustível é decisão do host. Falhas: {@code missing_materials} (com {@code missing}),
 * {@code missing_fuel}, {@code no_station}, {@code no_space_for_table}, {@code unreachable}.
 */
final class CompanionSmeltTask extends CompanionTask {
    private static final double RADIUS = CompanionCraftTask.TABLE_RADIUS;
    private static final double REACH = 4.0;
    private static final int SLOT_INPUT = 0;
    private static final int SLOT_FUEL = 1;
    private static final int SLOT_RESULT = 2;
    /** Parada (apagada sem combustível, ou sem a entrada) por isto: desiste. */
    private static final int STALL_TICKS = 100;

    private enum Phase { START, GO, COOK, PICKUP }

    private final Item item;
    private final int count;
    private Phase phase = Phase.START;
    private Item input;
    private BlockPos furnace;
    private boolean owned;
    private int inserted;
    private int collected;
    private int stalled;
    private int shown = -1;
    private CompanionWalker walker;
    private CompanionDigger digger;
    private Result after;
    private Map<String, Integer> missing = Map.of();

    CompanionSmeltTask(CompanionEntity mob, CompanionController controller, Item item, int count) {
        super(mob, controller, "craft");
        this.item = item;
        this.count = Math.max(1, Math.min(CompanionCraftTask.MAX_COUNT, count));
    }

    static boolean isFurnace(String station) {
        String t = station == null ? "" : station.trim().toLowerCase(Locale.ROOT);
        return "furnace".equals(t) || "minecraft:furnace".equals(t) || "smelter".equals(t);
    }

    @Override
    int timeoutTicks() {
        return 20 * 60 + this.count * 20 * 12;
    }

    @Override
    protected Result work(ServerLevel level, long now) {
        return switch (this.phase) {
            case START -> this.tickStart(level, now);
            case GO -> this.tickGo(level, now);
            case COOK -> this.tickCook(level, now);
            case PICKUP -> this.tickPickup(level, now);
        };
    }

    private Result tickStart(ServerLevel level, long now) {
        Map<Item, Integer> carried = CompanionCrafting.inventory(this.mob);
        for (Item from : carried.keySet()) {
            if (smeltsTo(level, from) == this.item) {
                this.input = from;
                break;
            }
        }
        if (this.input == null) {
            return Result.fail("missing_materials");
        }
        int have = carried.get(this.input);
        if (have < this.count) {
            this.missing = Map.of(CompanionWork.id(this.input), this.count - have);
            return Result.fail("missing_materials");
        }
        double fuel = 0.0;
        for (Map.Entry<Item, Integer> e : carried.entrySet()) {
            fuel += e.getKey() == this.input ? 0.0 : perFuel(e.getKey()) * e.getValue();
        }
        if (fuel + 1.0E-6 < this.count) {
            this.missing = Map.of(CompanionWork.id(Items.COAL), (int) Math.ceil((this.count - fuel) / 8.0));
            return Result.fail("missing_fuel");
        }
        this.furnace = findEmpty(level, this.mob.blockPosition());
        if (this.furnace == null) {
            if (CompanionWork.count(this.mob, Items.FURNACE) <= 0) {
                return Result.fail("no_station");
            }
            BlockPos spot = CompanionWork.placeSpotNear(level, this.mob);
            if (spot == null) {
                return Result.fail("no_space_for_table");
            }
            if (!CompanionWork.placeBlock(level, this.mob, Items.FURNACE, spot, this.mob.getDirection())) {
                return Result.fail("cannot_place_table");
            }
            this.controller.playAuto("give", CompanionEntity.MODE_ONCE, 0);
            this.furnace = spot;
            this.owned = true;
        }
        this.phase = Phase.COOK;
        if (this.tooFar()) {
            this.walker = new CompanionWalker(this.mob).to(this.furnace, 2.0, now);
            this.phase = Phase.GO;
        }
        return null;
    }

    private Result tickGo(ServerLevel level, long now) {
        if (!this.tooFar()) {
            this.walker.stop();
            this.phase = Phase.COOK;
            return null;
        }
        return this.walker.tick(level, now) == CompanionWalker.Status.FAILED
                ? this.done(level, now, Result.fail("unreachable")) : null;
    }

    private Result tickCook(ServerLevel level, long now) {
        if (!(level.getBlockEntity(this.furnace) instanceof AbstractFurnaceBlockEntity be)) {
            return Result.fail("no_station");
        }
        Vec3 c = Vec3.atCenterOf(this.furnace);
        this.mob.getLookControl().setLookAt(c.x, c.y, c.z);
        if (this.inserted == 0) {
            for (ItemStack s : CompanionWork.take(this.mob, t -> t.is(this.input), this.count)) {
                this.inserted += s.getCount();
            }
            if (this.inserted <= 0) {
                return this.done(level, now, Result.fail("missing_materials"));
            }
            be.setItem(SLOT_INPUT, new ItemStack(this.input, this.inserted));
            be.setChanged();
            this.controller.playAuto("give", CompanionEntity.MODE_ONCE, 0);
        }
        ItemStack out = be.getItem(SLOT_RESULT);
        if (out.is(this.item)) {
            ItemStack taken = be.removeItem(SLOT_RESULT, out.getCount());
            this.collected += taken.getCount();
            CompanionWork.store(level, this.mob, taken);
            be.setChanged();
        }
        if (this.collected != this.shown) {
            this.shown = this.collected;
            this.emit("fundindo", "Fundindo " + CompanionWork.id(this.item) + ": " + this.collected + "/" + this.inserted,
                    (double) this.collected / this.inserted);
        }
        if (this.collected >= this.inserted) {
            return this.done(level, now, this.collected >= this.count ? Result.ok() : Result.fail("missing_materials"));
        }
        int left = be.getItem(SLOT_INPUT).getCount();
        boolean lit = level.getBlockState(this.furnace).getOptionalValue(AbstractFurnaceBlock.LIT).orElse(false);
        boolean waiting = left <= 0 || (!lit && be.getItem(SLOT_FUEL).isEmpty() && !this.refuel(be, left));
        this.stalled = waiting ? this.stalled + 1 : 0;
        if (this.stalled <= STALL_TICKS) {
            return null;
        }
        if (left <= 0) {
            return this.done(level, now, Result.fail("missing_materials")); // alguém tirou a entrada da fornalha
        }
        this.missing = Map.of(CompanionWork.id(Items.COAL), (int) Math.ceil(left / 8.0));
        return this.done(level, now, Result.fail("missing_fuel"));
    }

    /** Põe o combustível que carrega para {@code items} itens: carvão primeiro, depois tábuas e troncos. */
    private boolean refuel(AbstractFurnaceBlockEntity be, int items) {
        Item best = null;
        for (Item f : CompanionCrafting.inventory(this.mob).keySet()) {
            if (f != this.input && perFuel(f) > (best == null ? 0.0 : perFuel(best))) {
                best = f;
            }
        }
        if (best == null) {
            return false;
        }
        Item fuel = best;
        int n = 0;
        for (ItemStack s : CompanionWork.take(this.mob, t -> t.is(fuel), (int) Math.ceil(items / perFuel(fuel)))) {
            n += s.getCount();
        }
        if (n <= 0) {
            return false;
        }
        be.setItem(SLOT_FUEL, new ItemStack(fuel, n));
        be.setChanged();
        return true;
    }

    /** Devolve à mochila o que sobrou na fornalha e, se ela é dele, recolhe. */
    private Result done(ServerLevel level, long now, Result result) {
        this.empty(level);
        if (this.owned && level.getBlockState(this.furnace).is(Blocks.FURNACE) && !this.tooFar()) {
            this.after = result;
            this.digger = new CompanionDigger(this.mob, this.controller);
            this.digger.start(level, this.furnace, false, false, s -> s.is(Items.FURNACE), now);
            this.phase = Phase.PICKUP;
            return null;
        }
        this.owned = false;
        return result;
    }

    private Result tickPickup(ServerLevel level, long now) {
        if (this.digger.tick(level, now) == CompanionDigger.Status.RUNNING) {
            return null;
        }
        if (level.getBlockState(this.furnace).isAir()) {
            this.owned = false;
            CompanionWork.collectDrops(level, this.mob, Vec3.atCenterOf(this.furnace), 4.0, st -> st.is(Items.FURNACE),
                    new LinkedHashMap<>());
        }
        return this.after;
    }

    private void empty(ServerLevel level) {
        if (this.inserted > 0 && level.getBlockEntity(this.furnace) instanceof AbstractFurnaceBlockEntity be) {
            for (int slot : new int[]{SLOT_RESULT, SLOT_INPUT, SLOT_FUEL}) {
                ItemStack s = be.getItem(slot);
                if (!s.isEmpty()) {
                    CompanionWork.store(level, this.mob, be.removeItem(slot, s.getCount()));
                }
            }
            be.setChanged();
        }
        this.inserted = 0;
    }

    private boolean tooFar() {
        return this.mob.getEyePosition().distanceTo(Vec3.atCenterOf(this.furnace)) > REACH;
    }

    private static Item smeltsTo(ServerLevel level, Item from) {
        SingleRecipeInput in = new SingleRecipeInput(new ItemStack(from));
        return level.recipeAccess().getRecipeFor(RecipeType.SMELTING, in, level)
                .map(h -> h.value().assemble(in).getItem()).orElse(null);
    }

    /** Itens que uma unidade do combustível funde (0 = não é combustível daqui). */
    private static double perFuel(Item item) {
        ItemStack s = new ItemStack(item);
        if (s.is(Items.COAL) || s.is(Items.CHARCOAL)) {
            return 8.0;
        }
        return s.is(ItemTags.LOGS_THAT_BURN) || (s.is(ItemTags.PLANKS) && !s.is(Items.CRIMSON_PLANKS) && !s.is(Items.WARPED_PLANKS))
                ? 1.5 : 0.0;
    }

    /** A fornalha vazia (entrada e saída) mais perto. */
    private static BlockPos findEmpty(ServerLevel level, BlockPos from) {
        int r = (int) Math.ceil(RADIUS);
        BlockPos best = null;
        for (BlockPos p : BlockPos.betweenClosed(from.offset(-r, -2, -r), from.offset(r, 3, r))) {
            if (p.distSqr(from) <= RADIUS * RADIUS && (best == null || p.distSqr(from) < best.distSqr(from))
                    && level.getBlockState(p).is(Blocks.FURNACE)
                    && level.getBlockEntity(p) instanceof AbstractFurnaceBlockEntity be
                    && be.getItem(SLOT_INPUT).isEmpty() && be.getItem(SLOT_RESULT).isEmpty()) {
                best = p.immutable();
            }
        }
        return best;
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
        // Interrompida: o minério e a fornalha dele voltam para a mochila se está perto; senão ficam lá.
        if (this.furnace != null && this.mob.position().distanceTo(Vec3.atCenterOf(this.furnace)) <= 6.0) {
            this.empty(level);
            if (this.owned && level.getBlockState(this.furnace).is(Blocks.FURNACE)) {
                level.destroyBlock(this.furnace, false, this.mob);
                CompanionWork.store(level, this.mob, new ItemStack(Items.FURNACE));
            }
        }
        this.owned = false;
        this.mob.restoreWeapon();
    }

    @Override
    protected Map<String, Value> data() {
        Map<String, Value> d = new LinkedHashMap<>();
        d.put("item", ProtoValues.str(CompanionWork.id(this.item)));
        d.put("count", ProtoValues.integer(this.count));
        d.put("station", ProtoValues.str("furnace"));
        d.put("crafted", ProtoValues.str(CompanionWork.id(this.item) + " x" + this.collected));
        if (!this.missing.isEmpty()) {
            d.put("missing", CompanionWork.countValue(this.missing));
        }
        return d;
    }
}
