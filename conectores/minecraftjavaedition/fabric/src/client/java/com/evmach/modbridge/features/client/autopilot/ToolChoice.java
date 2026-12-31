package com.evmach.modbridge.features.client.autopilot;

import java.util.List;

import com.evmach.modbridge.server.ItemKinds;

import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.resources.Identifier;
import net.minecraft.tags.BlockTags;
import net.minecraft.tags.ItemTags;
import net.minecraft.world.entity.player.Inventory;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.level.block.state.BlockState;

/**
 * A ferramenta para quebrar um bloco, com a mesma regra do parceiro ({@code CompanionWork#chooseTool}): pelo TIPO do
 * bloco (tags {@code mineable/*}: machado, picareta, pá, enxada; tesoura nas folhas e no que ela corta); entre as do
 * tipo certo, a mais rápida, depois a com mais durabilidade sobrando; nunca uma arma e nunca uma ferramenta gasta
 * (~5% de durabilidade). Procura primeiro na barra (1–9) e, se a do tipo só estiver na mochila, ela vai para a barra.
 * Sem a do tipo: mão vazia (slot vazio da barra; senão um item que não é ferramenta nem arma). Bloco que exige a
 * ferramenta certa para dar o drop e nenhuma serve → {@code missing_tool} (com a mais simples que serviria).
 */
final class ToolChoice {
    /** Abaixo disto da durabilidade a ferramenta é "gasta". */
    private static final double WORN_FRACTION = 0.05;

    /** Ferramentas de teste para dizer qual falta, da mais simples para a melhor (como o parceiro). */
    private static final List<String> TOOL_PROBES = List.of(
            "wooden_pickaxe", "stone_pickaxe", "copper_pickaxe", "iron_pickaxe", "diamond_pickaxe", "netherite_pickaxe",
            "wooden_shovel", "wooden_axe", "wooden_hoe", "shears", "wooden_sword");

    /**
     * Escolha: {@code slot} no inventário (0-8 barra, 9-35 mochila; -1 = nenhum), se é a ferramenta do tipo
     * ({@code tool}) e, quando falta, a mais simples que serviria ({@code needed}).
     */
    record Choice(int slot, boolean tool, boolean missing, String needed) {
        static Choice lacking(String needed) {
            return new Choice(-1, false, true, needed);
        }
    }

    private ToolChoice() {
    }

    static Choice choose(Inventory inventory, BlockState state) {
        boolean requires = state.requiresCorrectToolForDrops();
        int hotbar = Inventory.getSelectionSize();
        int best = -1;
        float bestSpeed = 0.0F;
        int bestLeft = -1;
        for (int slot = 0; slot < Inventory.INVENTORY_SIZE; slot++) {
            ItemStack stack = inventory.getItem(slot);
            if (!fits(stack, state, requires)) {
                continue;
            }
            float speed = stack.getDestroySpeed(state);
            int left = durabilityLeft(stack);
            boolean better = best < 0 || speed > bestSpeed || (speed == bestSpeed && left > bestLeft)
                    // empate exato: prefere a que já está na barra (não precisa mexer no inventário)
                    || (speed == bestSpeed && left == bestLeft && best >= hotbar && slot < hotbar);
            if (better) {
                best = slot;
                bestSpeed = speed;
                bestLeft = left;
            }
        }
        if (best >= 0) {
            return new Choice(best, true, false, "");
        }
        if (requires) {
            return Choice.lacking(neededTool(state));
        }
        return new Choice(handSlot(inventory), false, false, "");
    }

    /**
     * Slot da barra para quebrar "com a mão": o selecionado se vazio; senão o primeiro vazio; senão um item sem
     * durabilidade que não é arma (bloco, comida...), preferindo o selecionado; senão uma ferramenta de outro tipo;
     * nunca uma arma (-1 se a barra só tiver armas).
     */
    static int handSlot(Inventory inventory) {
        int hotbar = Inventory.getSelectionSize();
        int selected = inventory.getSelectedSlot();
        if (inventory.getItem(selected).isEmpty()) {
            return selected;
        }
        for (int slot = 0; slot < hotbar; slot++) {
            if (inventory.getItem(slot).isEmpty()) {
                return slot;
            }
        }
        if (plainItem(inventory.getItem(selected))) {
            return selected;
        }
        for (int slot = 0; slot < hotbar; slot++) {
            if (plainItem(inventory.getItem(slot))) {
                return slot;
            }
        }
        if (!isWeapon(inventory.getItem(selected))) {
            return selected;
        }
        for (int slot = 0; slot < hotbar; slot++) {
            if (!isWeapon(inventory.getItem(slot))) {
                return slot;
            }
        }
        return -1;
    }

    /** Ferramenta do tipo do bloco, inteira e (se o bloco exige) a certa para o drop. */
    static boolean fits(ItemStack stack, BlockState state, boolean requires) {
        return rightKind(stack, state) && !worn(stack) && !isWeapon(stack)
                && (!requires || stack.isCorrectToolForDrops(state));
    }

    /** O item é ferramenta do tipo indicado para o bloco (tags {@code mineable/*}; tesoura nas folhas e no que corta). */
    static boolean rightKind(ItemStack stack, BlockState state) {
        if (stack.isEmpty()) {
            return false;
        }
        if (stack.is(Items.SHEARS)) {
            return state.is(BlockTags.LEAVES) || stack.getDestroySpeed(state) > 1.0F;
        }
        return (state.is(BlockTags.MINEABLE_WITH_AXE) && stack.is(ItemTags.AXES))
                || (state.is(BlockTags.MINEABLE_WITH_PICKAXE) && stack.is(ItemTags.PICKAXES))
                || (state.is(BlockTags.MINEABLE_WITH_SHOVEL) && stack.is(ItemTags.SHOVELS))
                || (state.is(BlockTags.MINEABLE_WITH_HOE) && stack.is(ItemTags.HOES));
    }

    /** Arma: espada, lança, maça, tridente, arco, besta (o machado é ferramenta). */
    static boolean isWeapon(ItemStack stack) {
        if (stack.isEmpty()) {
            return false;
        }
        List<String> kinds = ItemKinds.of(stack);
        return kinds.contains(ItemKinds.WEAPON) && !kinds.contains(ItemKinds.TOOL);
    }

    /** Item "neutro" para quebrar com a mão: sem durabilidade (não gasta) e não é arma. */
    private static boolean plainItem(ItemStack stack) {
        return !stack.isEmpty() && !stack.isDamageableItem() && !isWeapon(stack);
    }

    static boolean worn(ItemStack stack) {
        if (!stack.isDamageableItem()) {
            return false;
        }
        int left = stack.getMaxDamage() - stack.getDamageValue();
        return left <= Math.max(1, (int) Math.ceil(stack.getMaxDamage() * WORN_FRACTION));
    }

    private static int durabilityLeft(ItemStack stack) {
        return stack.isDamageableItem() ? stack.getMaxDamage() - stack.getDamageValue() : Integer.MAX_VALUE;
    }

    /** A ferramenta mais simples que tira o drop ("stone_pickaxe", sem namespace, como o parceiro), ou "". */
    static String neededTool(BlockState state) {
        for (String path : TOOL_PROBES) {
            Identifier key = Identifier.withDefaultNamespace(path);
            if (BuiltInRegistries.ITEM.containsKey(key)
                    && new ItemStack(BuiltInRegistries.ITEM.getValue(key)).isCorrectToolForDrops(state)) {
                return path;
            }
        }
        return "";
    }
}
