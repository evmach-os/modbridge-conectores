package com.evmach.modbridge.server;

import java.util.ArrayList;
import java.util.List;

import com.evmach.modbridge.core.Values;
import com.evmach.modbridge.protocol.v1.InventoryItem;

import net.minecraft.core.Holder;
import net.minecraft.core.component.DataComponents;
import net.minecraft.tags.ItemTags;
import net.minecraft.world.entity.EquipmentSlot;
import net.minecraft.world.food.FoodProperties;
import net.minecraft.world.item.BlockItem;
import net.minecraft.world.item.BowItem;
import net.minecraft.world.item.CrossbowItem;
import net.minecraft.world.item.EggItem;
import net.minecraft.world.item.EnderpearlItem;
import net.minecraft.world.item.ExperienceBottleItem;
import net.minecraft.world.item.IceBallItem;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.MaceItem;
import net.minecraft.world.item.PotionItem;
import net.minecraft.world.item.ShieldItem;
import net.minecraft.world.item.SnowballItem;
import net.minecraft.world.item.ThrowablePotionItem;
import net.minecraft.world.item.TridentItem;
import net.minecraft.world.item.WindChargeItem;
import net.minecraft.world.item.alchemy.PotionContents;
import net.minecraft.world.item.equipment.Equippable;

/**
 * Itens do Minecraft no vocabulário do protocolo 1.3 ({@code InventoryItem}): categorias genéricas
 * ({@code kinds}), durabilidade e extras do jogo ({@code nutrition}/{@code saturation} da comida,
 * {@code charged} da besta, {@code potion}). Só lê o {@link ItemStack}: serve aos dois lados.
 */
public final class ItemKinds {
    public static final String FOOD = "food";
    public static final String WEAPON = "weapon";
    public static final String MELEE = "melee";
    public static final String SWORD = "sword";
    public static final String AXE = "axe";
    public static final String RANGED = "ranged";
    public static final String BOW = "bow";
    public static final String CROSSBOW = "crossbow";
    public static final String AMMO = "ammo";
    public static final String ARROW = "arrow";
    public static final String SHIELD = "shield";
    public static final String TOOL = "tool";
    public static final String BLOCK = "block";
    public static final String POTION = "potion";
    public static final String ARMOR = "armor";
    public static final String THROWABLE = "throwable";

    private ItemKinds() {
    }

    /** ID do item ("minecraft:bow"); vazio para slot vazio (nunca "minecraft:air"). */
    public static String id(ItemStack stack) {
        return stack == null || stack.isEmpty() ? "" : EntityMapper.itemId(stack);
    }

    /** Um slot vazio: id "" e count 0, com o índice do slot. */
    public static InventoryItem empty(int slot) {
        return InventoryItem.newBuilder().setSlot(slot).build();
    }

    /** O item de um slot ({@code slot} = índice no inventário; -1 = mão secundária/armadura). */
    public static InventoryItem item(ItemStack stack, int slot) {
        if (stack == null || stack.isEmpty()) {
            return empty(slot);
        }
        InventoryItem.Builder b = InventoryItem.newBuilder()
                .setSlot(slot)
                .setId(EntityMapper.itemId(stack))
                .setName(stack.getHoverName().getString())
                .setCount(stack.getCount())
                .setMaxCount(stack.getMaxStackSize())
                .addAllKinds(of(stack));
        if (stack.isDamageableItem()) {
            int max = stack.getMaxDamage();
            b.setDurability(Math.max(0, max - stack.getDamageValue()));
            b.setMaxDurability(max);
        }
        FoodProperties food = stack.get(DataComponents.FOOD);
        if (food != null) {
            b.putExtra("nutrition", Values.of(food.nutrition()));
            b.putExtra("saturation", Values.of((double) food.saturation()));
        }
        if (stack.getItem() instanceof CrossbowItem) {
            b.putExtra("charged", Values.of(CrossbowItem.isCharged(stack)));
        }
        PotionContents potion = stack.get(DataComponents.POTION_CONTENTS);
        if (potion != null) {
            potion.potion().flatMap(Holder::getRegisteredNameIfPresent)
                    .ifPresent(name -> b.putExtra("potion", Values.of(name)));
        }
        return b.build();
    }

    /**
     * Categorias do item, sem repetição (várias por item). Comida = componente FOOD; espada/machado/
     * lança/flecha/picareta/pá/enxada pelas tags; arco, besta, tridente, maça, escudo, poções e
     * arremessáveis pela classe do item; escudo também pelo componente BLOCKS_ATTACKS; armadura =
     * equipável num slot de armadura do corpo.
     */
    public static List<String> of(ItemStack stack) {
        List<String> kinds = new ArrayList<>(4);
        if (stack == null || stack.isEmpty()) {
            return kinds;
        }
        Item item = stack.getItem();
        if (stack.has(DataComponents.FOOD)) {
            add(kinds, FOOD);
        }
        if (stack.is(ItemTags.SWORDS)) {
            add(kinds, SWORD, MELEE, WEAPON);
        }
        if (stack.is(ItemTags.AXES)) {
            add(kinds, AXE, MELEE, WEAPON, TOOL);
        }
        if (stack.is(ItemTags.SPEARS) || item instanceof MaceItem) {
            add(kinds, MELEE, WEAPON);
        }
        if (item instanceof TridentItem) {
            add(kinds, MELEE, WEAPON, RANGED, THROWABLE);
        }
        if (item instanceof BowItem) {
            add(kinds, BOW, RANGED, WEAPON);
        }
        if (item instanceof CrossbowItem) {
            add(kinds, CROSSBOW, RANGED, WEAPON);
        }
        if (stack.is(ItemTags.ARROWS)) {
            add(kinds, AMMO, ARROW);
        }
        if (item instanceof ShieldItem || stack.has(DataComponents.BLOCKS_ATTACKS)) {
            add(kinds, SHIELD);
        }
        if (stack.is(ItemTags.PICKAXES) || stack.is(ItemTags.SHOVELS) || stack.is(ItemTags.HOES)) {
            add(kinds, TOOL);
        }
        if (item instanceof BlockItem) {
            add(kinds, BLOCK);
        }
        if (item instanceof PotionItem) {
            add(kinds, POTION);
            if (item instanceof ThrowablePotionItem) {
                add(kinds, THROWABLE);
            }
        }
        if (isArmor(stack)) {
            add(kinds, ARMOR);
        }
        if (item instanceof SnowballItem || item instanceof EggItem || stack.is(ItemTags.EGGS)
                || item instanceof EnderpearlItem || item instanceof WindChargeItem
                || item instanceof ExperienceBottleItem || item instanceof IceBallItem) {
            add(kinds, THROWABLE);
        }
        return kinds;
    }

    /**
     * Armadura: nas tags de armadura (cabeça/peito/pernas/pés) ou equipável num slot de armadura do
     * corpo com modelo de equipamento (exclui abóbora e cabeças, que só vão na cabeça).
     */
    public static boolean isArmor(ItemStack stack) {
        if (stack.is(ItemTags.HEAD_ARMOR) || stack.is(ItemTags.CHEST_ARMOR) || stack.is(ItemTags.LEG_ARMOR)
                || stack.is(ItemTags.FOOT_ARMOR)) {
            return true;
        }
        Equippable equippable = stack.get(DataComponents.EQUIPPABLE);
        return equippable != null && equippable.slot().getType() == EquipmentSlot.Type.HUMANOID_ARMOR
                && equippable.assetId().isPresent();
    }

    private static void add(List<String> kinds, String... values) {
        for (String v : values) {
            if (!kinds.contains(v)) {
                kinds.add(v);
            }
        }
    }
}
