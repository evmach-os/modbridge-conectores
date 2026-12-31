package com.evmach.modbridge.features.companion;

import com.evmach.modbridge.features.util.ProtoValues;
import com.evmach.modbridge.protocol.v1.Event;
import com.evmach.modbridge.protocol.v1.Value;
import com.evmach.modbridge.server.EntityMapper;
import com.evmach.modbridge.server.ServerEvents;
import java.util.Map;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.world.InteractionHand;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.item.ItemStack;

/** Eventos {@code companion.*} (CONTRACTS.md §5). */
public final class CompanionEvents {
    public static final String INTERACT = "companion.interact";
    public static final String ACTION_FINISHED = "companion.action_finished";
    /** Protocolo 1.4: alguém passou um item ao companheiro (agachado + clique, ou jogando perto dele). */
    public static final String ITEM_RECEIVED = "companion.item_received";
    public static final String SOURCE_CLICK = "click";
    public static final String SOURCE_THROWN = "thrown";

    private CompanionEvents() {
    }

    /**
     * Clique direito do jogador no companheiro. {@code inventoryFull}: estava agachado com um item que
     * não coube no companheiro (dado {@code inventory_full = true}).
     */
    static void interact(Player player, CompanionEntity companion, InteractionHand hand, boolean inventoryFull) {
        ItemStack held = player.getItemInHand(hand);
        Event.Builder e = Event.newBuilder()
                .setType(INTERACT)
                .setTimestampMs(System.currentTimeMillis())
                .setSource(EntityMapper.ref(player))
                .setTarget(EntityMapper.ref(companion))
                .putData("hand", ProtoValues.str(hand == InteractionHand.MAIN_HAND ? "main" : "off"))
                .putData("item", ProtoValues.str(itemId(held)))
                .putData("sneaking", ProtoValues.bool(player.isShiftKeyDown()));
        if (!held.isEmpty()) {
            e.putData("item_count", ProtoValues.integer(held.getCount()));
        }
        if (inventoryFull) {
            e.putData("inventory_full", ProtoValues.bool(true));
        }
        ServerEvents.emit(e);
    }

    /**
     * {@code companion.item_received}: source = quem deu, target = o companheiro; data {@code item},
     * {@code count}, {@code from}, {@code source} ("click" | "thrown"), {@code slot} onde foi parar
     * ("main" | "off" | "head" | "chest" | "legs" | "feet" | "backpack") e {@code equipped}.
     */
    static void itemReceived(CompanionEntity companion, Entity from, String item, int count, String source,
                             String slot, boolean equipped) {
        companion.onGiftReceived(item); // protocolo 1.6: expressão surprised (minério: love)
        Event.Builder e = Event.newBuilder()
                .setType(ITEM_RECEIVED)
                .setTimestampMs(System.currentTimeMillis())
                .setTarget(EntityMapper.ref(companion))
                .putData("item", ProtoValues.str(item))
                .putData("count", ProtoValues.integer(count))
                .putData("from", ProtoValues.str(from == null ? "" : EntityMapper.ref(from).getId()))
                .putData("source", ProtoValues.str(source))
                .putData("slot", ProtoValues.str(slot))
                .putData("equipped", ProtoValues.bool(equipped));
        if (from != null) {
            e.setSource(EntityMapper.ref(from));
        }
        ServerEvents.emit(e);
    }

    /** Fim (com sucesso ou não) de uma ação pedida por ControlCompanion. */
    static void actionFinished(CompanionEntity companion, String action, boolean success, String reason,
                               Map<String, Value> extra) {
        Event.Builder e = Event.newBuilder()
                .setType(ACTION_FINISHED)
                .setTimestampMs(System.currentTimeMillis())
                .setSource(EntityMapper.ref(companion))
                .putData("action", ProtoValues.str(action))
                .putData("success", ProtoValues.bool(success));
        if (reason != null && !reason.isEmpty()) {
            e.putData("reason", ProtoValues.str(reason));
        }
        if (extra != null) {
            e.putAllData(extra);
        }
        ServerEvents.emit(e);
    }

    /** "minecraft:stone" para uma pilha, ou "" se vazia. */
    public static String itemId(ItemStack stack) {
        if (stack == null || stack.isEmpty()) {
            return "";
        }
        return BuiltInRegistries.ITEM.getKey(stack.getItem()).toString();
    }
}
