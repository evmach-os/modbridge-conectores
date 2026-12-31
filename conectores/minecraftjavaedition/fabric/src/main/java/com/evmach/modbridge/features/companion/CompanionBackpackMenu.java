package com.evmach.modbridge.features.companion;

import net.minecraft.network.chat.Component;
import net.minecraft.world.Container;
import net.minecraft.world.SimpleContainer;
import net.minecraft.world.SimpleMenuProvider;
import net.minecraft.world.entity.EquipmentSlot;
import net.minecraft.world.entity.player.Inventory;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.inventory.AbstractContainerMenu;
import net.minecraft.world.inventory.MenuType;
import net.minecraft.world.inventory.Slot;
import net.minecraft.world.item.ItemStack;

/**
 * A mochila do companheiro aberta pelo dono: a tela de baú 9x5 do próprio jogo (o cliente não precisa de tela nova). As 4
 * primeiras fileiras são a mochila; a última, o que ele usa: mão, mão secundária, capacete, peitoral, calça e botas (o
 * resto da fileira não aceita nada). Tudo ao vivo: o que ele pega ou gasta com a tela aberta aparece na hora.
 */
final class CompanionBackpackMenu extends AbstractContainerMenu {
    private static final int COLUMNS = 9;
    private static final int ROWS = 5;
    private static final int SLOTS = COLUMNS * ROWS;
    private static final double MAX_DISTANCE = 12.0;
    private static final EquipmentSlot[] EQUIPMENT = {
            EquipmentSlot.MAINHAND, EquipmentSlot.OFFHAND, EquipmentSlot.HEAD, EquipmentSlot.CHEST, EquipmentSlot.LEGS,
            EquipmentSlot.FEET };

    private final CompanionEntity mob;

    private CompanionBackpackMenu(int id, Inventory inventory, CompanionEntity mob) {
        super(MenuType.GENERIC_9x5, id);
        this.mob = mob;
        Container worn = new Worn(mob);
        for (int i = 0; i < SLOTS; i++) {
            int x = 8 + i % COLUMNS * 18;
            int y = 18 + i / COLUMNS * 18;
            int equipment = i - CompanionEntity.BACKPACK_SIZE;
            this.addSlot(equipment < 0
                    ? new Slot(mob.getBackpack(), i, x, y, Slot.Section.CONTAINER)
                    : new WornSlot(worn, equipment, x, y));
        }
        this.addStandardInventorySlots(inventory, 8, 18 + ROWS * 18 + 13);
    }

    /** Abre para o jogador. */
    static void open(Player player, CompanionEntity mob) {
        player.openMenu(new SimpleMenuProvider((id, inventory, p) -> new CompanionBackpackMenu(id, inventory, mob),
                Component.literal("Mochila de ").append(mob.getName())));
    }

    /** Shift + clique: da mochila (ou do corpo) para o jogador; do jogador, só para a mochila. */
    @Override
    public ItemStack quickMoveStack(Player player, int index) {
        Slot slot = this.slots.get(index);
        if (!slot.hasItem() || !slot.mayPickup(player)) {
            return ItemStack.EMPTY;
        }
        ItemStack stack = slot.getItem();
        ItemStack before = stack.copy();
        boolean moved = index < SLOTS
                ? this.moveItemStackTo(stack, SLOTS, this.slots.size(), true)
                : this.moveItemStackTo(stack, 0, CompanionEntity.BACKPACK_SIZE, false);
        if (!moved) {
            return ItemStack.EMPTY;
        }
        if (stack.isEmpty()) {
            slot.setByPlayer(ItemStack.EMPTY);
        } else {
            slot.setChanged();
        }
        return before;
    }

    @Override
    public boolean stillValid(Player player) {
        return this.mob.isAlive() && !this.mob.isRemoved() && this.mob.level() == player.level()
                && this.mob.distanceTo(player) <= MAX_DISTANCE;
    }

    /** Uma casa da última fileira: só o que serve naquele lugar do corpo; as que sobram, nada. */
    private static final class WornSlot extends Slot {
        WornSlot(Container worn, int index, int x, int y) {
            super(worn, index, x, y, Slot.Section.CONTAINER);
        }

        @Override
        public boolean mayPlace(ItemStack stack) {
            int i = this.getContainerSlot();
            return i < EQUIPMENT.length && CompanionEntity.compatible(stack, EQUIPMENT[i]);
        }
    }

    /** O equipamento dele visto como um contêiner. */
    private static final class Worn extends SimpleContainer {
        private final CompanionEntity mob;

        Worn(CompanionEntity mob) {
            super(COLUMNS);
            this.mob = mob;
        }

        @Override
        public ItemStack getItem(int i) {
            return i < EQUIPMENT.length ? this.mob.getItemBySlot(EQUIPMENT[i]) : ItemStack.EMPTY;
        }

        @Override
        public void setItem(int i, ItemStack stack) {
            if (i < EQUIPMENT.length) {
                this.mob.setItemSlot(EQUIPMENT[i], stack);
            }
        }

        @Override
        public ItemStack removeItem(int i, int count) {
            ItemStack current = this.getItem(i);
            if (current.isEmpty() || count <= 0) {
                return ItemStack.EMPTY;
            }
            ItemStack taken = current.copyWithCount(Math.min(count, current.getCount()));
            this.setItem(i, current.copyWithCount(current.getCount() - taken.getCount()));
            return taken;
        }

        @Override
        public ItemStack removeItemNoUpdate(int i) {
            return this.removeItem(i, Integer.MAX_VALUE);
        }
    }
}
