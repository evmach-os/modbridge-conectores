package com.evmach.modbridge.features.companion;

import com.evmach.modbridge.features.util.ProtoValues;
import com.evmach.modbridge.protocol.v1.CommandReply;
import com.evmach.modbridge.protocol.v1.CommandResult;
import com.evmach.modbridge.protocol.v1.Event;
import com.evmach.modbridge.protocol.v1.ResultCode;
import com.evmach.modbridge.server.EntityMapper;
import com.evmach.modbridge.server.ServerEvents;
import net.minecraft.tags.DamageTypeTags;
import net.minecraft.world.damagesource.DamageSource;
import net.minecraft.world.entity.Entity;

/**
 * Regra de controle e eventos de estado do companheiro do protocolo 1.9 (CONTRACTS.md §22.4 e §22.5).
 *
 * <p>No Minecraft só o {@code downed} tira o controle do host: é o desligar do protocolo 1.6
 * ({@link CompanionEntity#isPoweredOff()}, inclusive o "inicializando"). Ao desligar saem, no mesmo instante e com a
 * mesma causa, {@code companion.shutdown} (de sempre), {@code companion.downed} e
 * {@code companion.control_released} ({@code cause = "downed"}); ao religar, {@code companion.rebooted},
 * {@code companion.recovered} e {@code companion.control_restored}. Enquanto isso, toda ordem responde
 * {@code UNAVAILABLE} com {@code data.cause} ({@link #unavailable}). O estado vem do próprio desligar (salvo no mundo),
 * então sobrevive a recarregar.
 */
public final class CompanionControl {
    public static final String CONTROL_RELEASED = "companion.control_released";
    public static final String CONTROL_RESTORED = "companion.control_restored";
    public static final String DOWNED = "companion.downed";
    public static final String RECOVERED = "companion.recovered";
    public static final String LOST = "companion.lost";

    /** {@code extra.control}: o host manda. */
    public static final String HOST = "host";
    /** {@code extra.control}: o jogo segura o companheiro. */
    public static final String GAME = "game";
    /** Única causa de soltar o controle no Minecraft. */
    public static final String CAUSE_DOWNED = "downed";

    private CompanionControl() {
    }

    /** {@code "host"} ou {@code "game"} (desligado ou inicializando). */
    public static String control(CompanionEntity c) {
        return c.isPoweredOff() ? GAME : HOST;
    }

    /** Causa do controle do jogo ({@code "downed"}) ou {@code ""} com o host no controle. */
    public static String cause(CompanionEntity c) {
        return c.isPoweredOff() ? CAUSE_DOWNED : "";
    }

    /**
     * Resposta a uma ordem com o jogo no controle: {@code UNAVAILABLE}, mensagem da §22.5 e {@code data.cause} (mais
     * {@code data.control} = "game" e, por compatibilidade com o 1.6, {@code data.powered} = false).
     */
    static CommandResult unavailable(CompanionEntity c) {
        String cause = cause(c);
        String message = "o jogo está controlando a companheira (" + cause + ")";
        CommandReply reply = CommandReply.newBuilder()
                .setCode(ResultCode.RESULT_CODE_UNAVAILABLE)
                .setMessage(message)
                .putData("cause", ProtoValues.str(cause))
                .putData("control", ProtoValues.str(GAME))
                .putData("powered", ProtoValues.bool(false))
                .build();
        return CommandResult.newBuilder()
                .setCode(ResultCode.RESULT_CODE_UNAVAILABLE)
                .setMessage(message)
                .setReply(reply)
                .build();
    }

    // ================================================================== eventos

    /**
     * Desligou (junto com o {@code companion.shutdown}): {@code companion.downed} (source = ele, target = quem
     * derrubou; {@code cause} igual à do shutdown, {@code category} genérica, {@code health}) e
     * {@code companion.control_released}.
     */
    static void downed(CompanionEntity c, String cause, DamageSource source) {
        long now = System.currentTimeMillis();
        Event.Builder e = Event.newBuilder()
                .setType(DOWNED)
                .setTimestampMs(now)
                .setSource(EntityMapper.ref(c))
                .putData("cause", ProtoValues.str(cause))
                .putData("category", ProtoValues.str(category(source)))
                .putData("health", ProtoValues.num(c.getHealth()))
                .putData("max_health", ProtoValues.num(c.getMaxHealth()));
        Entity attacker = source == null ? null : source.getEntity();
        if (attacker != null) {
            e.setTarget(EntityMapper.ref(attacker));
        }
        ServerEvents.emit(e);
        controlEvent(c, CONTROL_RELEASED, CAUSE_DOWNED, now);
    }

    /** Religou (junto com o {@code companion.rebooted}): {@code companion.recovered} e {@code control_restored}. */
    static void recovered(CompanionEntity c) {
        long now = System.currentTimeMillis();
        Event.Builder e = Event.newBuilder()
                .setType(RECOVERED)
                .setTimestampMs(now)
                .setSource(EntityMapper.ref(c))
                .putData("health", ProtoValues.num(c.getHealth()))
                .putData("max_health", ProtoValues.num(c.getMaxHealth()));
        ServerEvents.emit(e);
        controlEvent(c, CONTROL_RESTORED, CAUSE_DOWNED, now);
    }

    private static void controlEvent(CompanionEntity c, String type, String cause, long now) {
        ServerEvents.emit(Event.newBuilder()
                .setType(type)
                .setTimestampMs(now)
                .setSource(EntityMapper.ref(c))
                .putData("cause", ProtoValues.str(cause)));
    }

    /**
     * {@code companion.lost}: {@code distance_m} (-1 em outra dimensão), {@code reason} ({@code far} ou
     * {@code other_cell}), {@code threshold_m}, {@code world} dele e {@code owner_world}; target = o dono.
     */
    static void lost(CompanionEntity c, Entity owner, double distance, String reason, double threshold) {
        ServerEvents.emit(Event.newBuilder()
                .setType(LOST)
                .setTimestampMs(System.currentTimeMillis())
                .setSource(EntityMapper.ref(c))
                .setTarget(EntityMapper.ref(owner))
                .putData("distance_m", ProtoValues.num(distance))
                .putData("reason", ProtoValues.str(reason))
                .putData("threshold_m", ProtoValues.num(threshold))
                .putData("world", ProtoValues.str(c.level().dimension().identifier().toString()))
                .putData("owner_world", ProtoValues.str(owner.level().dimension().identifier().toString())));
    }

    /** Categoria genérica do dano (§22.4: damage, fall, drown, fire, ...). */
    static String category(DamageSource source) {
        if (source == null) {
            return "damage";
        }
        if (source.is(DamageTypeTags.IS_FALL)) {
            return "fall";
        }
        if (source.is(DamageTypeTags.IS_DROWNING)) {
            return "drown";
        }
        if (source.is(DamageTypeTags.IS_FIRE)) {
            return "fire";
        }
        if (source.is(DamageTypeTags.IS_EXPLOSION)) {
            return "explosion";
        }
        if (source.is(DamageTypeTags.IS_PROJECTILE)) {
            return "projectile";
        }
        if (source.is(DamageTypeTags.IS_FREEZING)) {
            return "freeze";
        }
        return "damage";
    }
}
