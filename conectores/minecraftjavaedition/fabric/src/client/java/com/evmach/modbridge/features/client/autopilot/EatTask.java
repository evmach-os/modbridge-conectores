package com.evmach.modbridge.features.client.autopilot;

import java.util.Map;
import java.util.Set;

import com.evmach.modbridge.core.Values;
import com.evmach.modbridge.protocol.v1.Value;
import com.evmach.modbridge.server.ItemKinds;

import net.minecraft.client.multiplayer.MultiPlayerGameMode;
import net.minecraft.core.component.DataComponents;
import net.minecraft.world.InteractionHand;
import net.minecraft.world.entity.player.Inventory;
import net.minecraft.world.food.FoodProperties;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;

/**
 * {@code eat}: seleciona a melhor comida (ou o {@code item} pedido; da mochila vai para a barra), começa a usar
 * ({@code MultiPlayerGameMode#useItem}, sem clicar no bloco da mira) e segura o botão de usar até comer; depois solta e
 * volta ao slot anterior. "Melhor" = mais nutrição + saturação, sem as que fazem mal (carne podre, olho de aranha,
 * batata venenosa, baiacu, ensopado suspeito, fruta do coro) nem as preciosas (maçãs douradas) — essas só pedindo
 * pelo nome. Motivos: {@code no_food}, {@code not_hungry}, {@code cannot_eat}, {@code cannot_select},
 * {@code interrupted} (parou de comer sem consumir), {@code timeout}.
 */
final class EatTask extends AutopilotTask {
    private static final Set<Item> BAD = Set.of(Items.ROTTEN_FLESH, Items.SPIDER_EYE, Items.POISONOUS_POTATO,
            Items.PUFFERFISH, Items.SUSPICIOUS_STEW, Items.CHORUS_FRUIT);
    private static final Set<Item> PRECIOUS = Set.of(Items.GOLDEN_APPLE, Items.ENCHANTED_GOLDEN_APPLE);
    /** Tentativas de começar a comer (ticks). */
    private static final int START_TRIES = 3;
    /** Folga além do tempo de uso da comida (ticks). */
    private static final int EXTRA_TICKS = 40;

    private enum Phase { START, EATING }

    private final String itemArg;

    private Phase phase = Phase.START;
    private int phaseTicks;
    private int previousSlot = -1;
    private int hotbarSlot = -1;
    private Item food;
    private String foodId = "";
    private int countBefore;
    private int maxTicks;

    EatTask(long requestId, String item) {
        super("eat", requestId);
        this.itemArg = item == null ? "" : item.trim();
    }

    @Override
    Outcome begin(Pilot pilot) {
        if (pilot.minecraft.gameMode == null) {
            return Outcome.fail("no_game_mode");
        }
        Inventory inventory = pilot.player.getInventory();
        int slot;
        if (!itemArg.isEmpty()) {
            Item wanted = Hotbar.parseItem(itemArg);
            if (wanted == null) {
                return Outcome.fail("unknown_item").with("item", Values.of(itemArg));
            }
            slot = Hotbar.find(inventory, s -> s.is(wanted) && s.has(DataComponents.FOOD));
            if (slot < 0) {
                return Outcome.fail("no_food").with("item", Values.of(itemArg));
            }
        } else {
            slot = bestFood(inventory);
            if (slot < 0) {
                return Outcome.fail("no_food");
            }
        }
        ItemStack stack = inventory.getItem(slot);
        FoodProperties props = stack.get(DataComponents.FOOD);
        food = stack.getItem();
        foodId = ItemKinds.id(stack);
        if (props != null && !pilot.player.canEat(props.canAlwaysEat())) {
            return Outcome.fail("not_hungry").with("item", Values.of(foodId));
        }
        previousSlot = inventory.getSelectedSlot();
        hotbarSlot = Hotbar.bringToHotbar(pilot, slot);
        if (hotbarSlot < 0) {
            return Outcome.fail("cannot_select");
        }
        pilot.select(hotbarSlot);
        countBefore = inventory.getItem(hotbarSlot).getCount();
        maxTicks = inventory.getItem(hotbarSlot).getUseDuration(pilot.player) + EXTRA_TICKS;
        if (pilot.player.isUsingItem() && pilot.minecraft.gameMode != null) {
            pilot.minecraft.gameMode.releaseUsingItem(pilot.player); // escudo levantado etc.
        }
        return null;
    }

    /** Slot da melhor comida (barra e mochila), sem as ruins nem as preciosas; -1 se nenhuma. */
    static int bestFood(Inventory inventory) {
        int best = -1;
        double bestScore = -1.0;
        for (int slot = 0; slot < Inventory.INVENTORY_SIZE; slot++) {
            ItemStack stack = inventory.getItem(slot);
            if (stack.isEmpty() || BAD.contains(stack.getItem()) || PRECIOUS.contains(stack.getItem())) {
                continue;
            }
            FoodProperties props = stack.get(DataComponents.FOOD);
            if (props == null) {
                continue;
            }
            double score = props.nutrition() + props.saturation();
            // Empate: prefere a que já está na barra.
            if (score > bestScore || (score == bestScore && best >= Inventory.getSelectionSize()
                    && slot < Inventory.getSelectionSize())) {
                best = slot;
                bestScore = score;
            }
        }
        return best;
    }

    @Override
    void describeStart(Map<String, Value> data) {
        data.put("item", Values.of(foodId));
        data.put("slot", Values.of(hotbarSlot));
    }

    @Override
    Outcome tick(Pilot pilot) {
        phaseTicks++;
        MultiPlayerGameMode gameMode = pilot.minecraft.gameMode;
        if (gameMode == null) {
            return Outcome.fail("no_game_mode");
        }
        Inventory inventory = pilot.player.getInventory();
        switch (phase) {
            case START -> {
                if (inventory.getSelectedSlot() != hotbarSlot) {
                    pilot.select(hotbarSlot);
                }
                if (!inventory.getItem(hotbarSlot).is(food)) {
                    return Outcome.fail("no_food").with("item", Values.of(foodId));
                }
                gameMode.useItem(pilot.player, InteractionHand.MAIN_HAND);
                if (pilot.player.isUsingItem()) {
                    // Segura o botão de usar: sem ele, o vanilla solta o item no handleKeybinds deste tick.
                    pilot.controls.holdUse(pilot.minecraft, true);
                    phase = Phase.EATING;
                    phaseTicks = 0;
                    pilot.progress(this, "comendo", foodId, 0.0, 0L, null);
                    return null;
                }
                return phaseTicks >= START_TRIES ? Outcome.fail("cannot_eat") : null;
            }
            case EATING -> {
                if (pilot.player.isUsingItem()) {
                    if (phaseTicks > maxTicks) {
                        return Outcome.fail("timeout");
                    }
                    return null;
                }
                // Parou de usar: comeu se a pilha diminuiu (ou virou outra coisa, como a tigela do ensopado).
                ItemStack now = inventory.getItem(hotbarSlot);
                boolean consumed = !now.is(food) || now.getCount() < countBefore;
                pilot.controls.holdUse(pilot.minecraft, false);
                return consumed ? Outcome.ok() : Outcome.fail("interrupted");
            }
            default -> {
                return null;
            }
        }
    }

    @Override
    void release(Pilot pilot) {
        if (pilot.minecraft != null) {
            pilot.controls.holdUse(pilot.minecraft, false);
        }
        if (pilot.player != null && previousSlot >= 0 && previousSlot != hotbarSlot) {
            if (pilot.player.isUsingItem() && pilot.minecraft.gameMode != null) {
                pilot.minecraft.gameMode.releaseUsingItem(pilot.player);
            }
            pilot.select(previousSlot); // volta ao item anterior
        }
    }

    @Override
    void describeEnd(Pilot pilot, Map<String, Value> data) {
        data.put("item", Values.of(foodId));
        if (pilot.player != null) {
            data.put("food", Values.of(pilot.player.getFoodData().getFoodLevel()));
            data.put("saturation", Values.of((double) pilot.player.getFoodData().getSaturationLevel()));
        }
    }
}
