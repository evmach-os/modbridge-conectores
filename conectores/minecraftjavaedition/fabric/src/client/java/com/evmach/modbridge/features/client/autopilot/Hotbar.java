package com.evmach.modbridge.features.client.autopilot;

import java.util.Locale;
import java.util.OptionalInt;
import java.util.function.Predicate;

import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.resources.Identifier;
import net.minecraft.world.entity.player.Inventory;
import net.minecraft.world.inventory.ContainerInput;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.level.block.Block;

/**
 * Barra de atalhos do piloto: achar um item, trazê-lo da mochila para a barra com o clique de inventário do próprio
 * jogador (a troca "tecla numérica sobre o slot", {@code ContainerInput.SWAP} no {@code InventoryMenu}, sem abrir a
 * tela; o servidor valida como qualquer clique) e selecionar.
 */
final class Hotbar {
    private Hotbar() {
    }

    /** O item de um id ("minecraft:torch", "torch"); um id de bloco vale pelo item dele. null = desconhecido. */
    static Item parseItem(String raw) {
        if (raw == null || raw.isBlank()) {
            return null;
        }
        String text = raw.trim().toLowerCase(Locale.ROOT);
        Identifier id = Identifier.tryParse(text); // sem namespace = minecraft; inválido = null (sem exceção)
        if (id == null) {
            return null;
        }
        if (BuiltInRegistries.ITEM.containsKey(id)) {
            Item item = BuiltInRegistries.ITEM.getValue(id);
            if (item != null && item != Items.AIR) {
                return item;
            }
        }
        if (BuiltInRegistries.BLOCK.containsKey(id)) {
            Block block = BuiltInRegistries.BLOCK.getValue(id);
            Item item = block == null ? null : block.asItem();
            if (item != null && item != Items.AIR) {
                return item;
            }
        }
        return null;
    }

    /** Primeiro slot (0-35) que satisfaz, barra antes da mochila; -1 se nenhum. */
    static int find(Inventory inventory, Predicate<ItemStack> wanted) {
        int selected = inventory.getSelectedSlot();
        if (wanted.test(inventory.getItem(selected))) {
            return selected;
        }
        for (int slot = 0; slot < Inventory.INVENTORY_SIZE; slot++) {
            ItemStack stack = inventory.getItem(slot);
            if (!stack.isEmpty() && wanted.test(stack)) {
                return slot;
            }
        }
        return -1;
    }

    /**
     * Slot da barra que vai receber um item da mochila: o selecionado se vazio; senão o primeiro vazio; senão um que
     * não seja ferramenta, arma nem comida (preferindo o selecionado); senão o selecionado.
     */
    static int incomingSlot(Inventory inventory) {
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
        if (expendable(inventory.getItem(selected))) {
            return selected;
        }
        for (int slot = 0; slot < hotbar; slot++) {
            if (expendable(inventory.getItem(slot))) {
                return slot;
            }
        }
        return selected;
    }

    private static boolean expendable(ItemStack stack) {
        return !stack.isDamageableItem() && !ToolChoice.isWeapon(stack)
                && !stack.has(net.minecraft.core.component.DataComponents.FOOD);
    }

    /**
     * Garante o item do slot {@code invSlot} (0-35) na barra e devolve o slot da barra (0-8), ou -1 se não deu (sem
     * modo de jogo, outro menu aberto, clique recusado). Da mochila, troca com {@link #incomingSlot} por um clique
     * {@code SWAP} no inventário do jogador (o cliente prevê; o servidor confirma).
     */
    static int bringToHotbar(Pilot pilot, int invSlot) {
        int hotbar = Inventory.getSelectionSize();
        if (invSlot >= 0 && invSlot < hotbar) {
            return invSlot;
        }
        if (invSlot < hotbar || invSlot >= Inventory.INVENTORY_SIZE || pilot.minecraft.gameMode == null) {
            return -1;
        }
        var player = pilot.player;
        if (player.containerMenu != player.inventoryMenu) {
            return -1; // outro menu aberto: o clique iria para ele
        }
        Inventory inventory = player.getInventory();
        OptionalInt menuSlot = player.inventoryMenu.findSlot(inventory, invSlot);
        if (menuSlot.isEmpty()) {
            return -1;
        }
        int target = incomingSlot(inventory);
        Item moving = inventory.getItem(invSlot).getItem();
        pilot.minecraft.gameMode.handleContainerInput(player.inventoryMenu.containerId, menuSlot.getAsInt(), target,
                ContainerInput.SWAP, player);
        return inventory.getItem(target).is(moving) ? target : -1;
    }
}
