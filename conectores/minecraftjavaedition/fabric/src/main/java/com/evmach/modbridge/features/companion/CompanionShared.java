package com.evmach.modbridge.features.companion;

import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import net.minecraft.core.BlockPos;
import net.minecraft.core.NonNullList;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.util.Prediction;
import net.minecraft.world.entity.player.Inventory;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.crafting.CraftingInput;
import net.minecraft.world.item.crafting.Ingredient;
import net.minecraft.world.level.block.Block;

/**
 * Ponte pública (protocolo 1.7) do lado servidor do piloto automático do jogador ({@code features.player}) para o que
 * o parceiro já sabe fazer no jogo: ids/itens e as receitas ({@link CompanionCrafting}: índice incremental, plano com
 * intermediários e o limite de tempo dele) do craft/smelt. Só repassa: nenhuma regra nova mora aqui, e nada do mundo
 * fica guardado. (Protocolo 1.8: alvos, terreno e regra de quebra do scan/path saíram com eles.)
 */
public final class CompanionShared {
    private static final int NO_LOCATION = Integer.MIN_VALUE;

    private CompanionShared() {
    }

    // ================================================================== ids e itens

    public static String id(Item item) {
        return CompanionWork.id(item);
    }

    public static String id(Block block) {
        return CompanionWork.id(block);
    }

    /** Item pelo id ("torch", "minecraft:raw_iron"), ou null. */
    public static Item item(String raw) {
        return CompanionWork.item(raw);
    }

    /** Mapa id → quantidade como lista "id xN" (o formato do {@code missing}/{@code crafted} do protocolo). */
    public static List<String> countList(Map<String, Integer> counts) {
        return CompanionWork.countList(counts);
    }

    // ================================================================== receitas

    /**
     * O índice de receitas está pronto? Se não, avança mais um pedaço (~1 ms) — quem pede espera o próximo tick em
     * vez de montar tudo de uma vez.
     */
    public static boolean recipesReady(ServerLevel level) {
        return CompanionCrafting.ready(level);
    }

    /** Há receita de bancada que fabrica o item (só depois de {@link #recipesReady}). */
    public static boolean hasCraftingRecipe(ServerLevel level, Item item) {
        return !CompanionCrafting.recipesFor(level, item).isEmpty();
    }

    /** Plano do parceiro: passos (com os intermediários) e o que falta ("id" → quantidade). */
    public static final class CraftPlan {
        private final CompanionCrafting.Plan plan;

        private CraftPlan(CompanionCrafting.Plan plan) {
            this.plan = plan;
        }

        public boolean ok() {
            return this.plan.ok();
        }

        /** Algum passo é 3x3 (exige a mesa de trabalho). */
        public boolean needsTable() {
            return this.plan.needsTable();
        }

        public Map<String, Integer> missing() {
            return this.plan.missing();
        }

        public int steps() {
            return this.plan.steps().size();
        }

        /** Quantas vezes a receita do passo {@code i} é feita. */
        public int times(int i) {
            return this.plan.steps().get(i).times();
        }

        /** Item que o passo {@code i} fabrica. */
        public Item result(int i) {
            return this.plan.steps().get(i).recipe().result();
        }
    }

    /**
     * Plano para {@code count} unidades de {@code item} a partir do que o jogador tem (inventário principal e mão
     * secundária; a armadura não conta), com o limite de nós/tempo do planejador do parceiro.
     */
    public static CraftPlan planCraft(ServerLevel level, ServerPlayer player, Item item, int count) {
        return new CraftPlan(CompanionCrafting.plan(level, materials(player), item, count, false));
    }

    /** Mesa de trabalho a até 4 blocos de {@code from} (a mesma busca do craft do parceiro), ou null. */
    public static BlockPos findCraftingTable(ServerLevel level, BlockPos from) {
        return CompanionCraftTask.findTable(level, from);
    }

    /** O que o jogador pode usar como material, somado por item (inventário principal e mão secundária). */
    public static Map<Item, Integer> materials(ServerPlayer player) {
        Map<Item, Integer> out = new HashMap<>();
        Inventory inv = player.getInventory();
        for (int slot : materialSlots(inv)) {
            ItemStack s = inv.getItem(slot);
            if (!s.isEmpty()) {
                out.merge(s.getItem(), s.getCount(), Integer::sum);
            }
        }
        return out;
    }

    /**
     * Fabrica UMA vez a receita do passo {@code step} com o que o jogador tem (como o parceiro faz na mochila dele):
     * consome os ingredientes, guarda o resultado e as sobras (balde vazio...) no inventário — o que não couber cai no
     * chão, como no jogo. Devolve uma cópia do resultado, ou vazio se faltou material.
     */
    public static ItemStack craftOnce(ServerLevel level, ServerPlayer player, CraftPlan plan, int step) {
        CompanionCrafting.Entry e = plan.plan.steps().get(step).recipe();
        Inventory inv = player.getInventory();
        int[] slots = materialSlots(inv);
        Map<Integer, Integer> used = new HashMap<>();
        List<ItemStack> grid = new ArrayList<>(e.slots().size());
        for (Optional<Ingredient> slot : e.slots()) {
            if (slot.isEmpty()) {
                grid.add(ItemStack.EMPTY);
                continue;
            }
            int loc = findLocation(inv, slots, slot.get(), used);
            if (loc == NO_LOCATION) {
                return ItemStack.EMPTY;
            }
            used.merge(loc, 1, Integer::sum);
            grid.add(inv.getItem(loc).copyWithCount(1));
        }
        CraftingInput input = CraftingInput.of(e.width(), e.height(), grid);
        if (!e.recipe().matches(input, level)) {
            return ItemStack.EMPTY;
        }
        ItemStack result = e.recipe().assemble(input);
        if (result.isEmpty()) {
            return ItemStack.EMPTY;
        }
        NonNullList<ItemStack> remaining = e.recipe().getRemainingItems(input);
        for (Map.Entry<Integer, Integer> u : used.entrySet()) {
            inv.removeItem(u.getKey(), u.getValue());
        }
        ItemStack copy = result.copy();
        // Como tirar da grade de fabricação: estatística "fabricado" e o pós-processamento do item.
        result.onCraftedBy(player, result.getCount());
        inv.placeItemBackInInventory(result, Prediction.SERVER_ONLY);
        for (ItemStack r : remaining) {
            if (!r.isEmpty()) {
                inv.placeItemBackInInventory(r.copy(), Prediction.SERVER_ONLY);
            }
        }
        return copy;
    }

    /** Slots que valem como material: os 36 do inventário principal (barra inclusive) e a mão secundária. */
    private static int[] materialSlots(Inventory inv) {
        int main = inv.getNonEquipmentItems().size();
        int[] out = new int[main + 1];
        for (int i = 0; i < main; i++) {
            out[i] = i;
        }
        out[main] = Inventory.SLOT_OFFHAND;
        return out;
    }

    private static int findLocation(Inventory inv, int[] slots, Ingredient ing, Map<Integer, Integer> used) {
        for (int slot : slots) {
            ItemStack s = inv.getItem(slot);
            if (!s.isEmpty() && ing.test(s) && s.getCount() > used.getOrDefault(slot, 0)) {
                return slot;
            }
        }
        return NO_LOCATION;
    }
}
