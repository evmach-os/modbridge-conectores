package com.evmach.modbridge.server;

import java.util.Collections;
import java.util.IdentityHashMap;
import java.util.Map;
import java.util.Set;

import com.evmach.modbridge.core.Values;
import com.evmach.modbridge.protocol.v1.EntityRef;
import com.evmach.modbridge.protocol.v1.Event;

import net.minecraft.server.level.ServerPlayer;
import net.minecraft.world.damagesource.DamageSource;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.LivingEntity;
import net.minecraft.world.entity.Mob;

/**
 * Eventos de entidade gerados pelos mixins (morte, dano, mudança de alvo, chat). A morte que
 * acontece dentro de um {@code hurtServer} é adiada até o fim dele, para sair depois do
 * entity.damaged correspondente.
 */
public final class EntityEvents {
    private static final Map<LivingEntity, Integer> HURT_DEPTH = new IdentityHashMap<>();
    private static final Map<LivingEntity, Float> HEALTH_BEFORE = new IdentityHashMap<>();
    private static final Map<LivingEntity, Event.Builder> PENDING_DEATH = new IdentityHashMap<>();
    private static final Set<LivingEntity> DIED_THIS_TICK = Collections.newSetFromMap(new IdentityHashMap<>());

    private EntityEvents() {
    }

    /** Início de LivingEntity#hurtServer. */
    public static synchronized void onHurtStart(LivingEntity entity) {
        int depth = HURT_DEPTH.getOrDefault(entity, 0) + 1;
        HURT_DEPTH.put(entity, depth);
        if (depth == 1) {
            HEALTH_BEFORE.put(entity, entity.getHealth());
        }
    }

    /** Fim de LivingEntity#hurtServer ({@code applied} = valor de retorno). */
    public static synchronized void onHurtEnd(LivingEntity entity, DamageSource source, float amount, boolean applied) {
        Integer d = HURT_DEPTH.get(entity);
        int depth = d == null ? 0 : d - 1;
        if (depth > 0) {
            HURT_DEPTH.put(entity, depth);
        } else {
            HURT_DEPTH.remove(entity);
        }
        if (applied && ServerRuntime.wantsEvents()) {
            Float before = depth > 0 ? null : HEALTH_BEFORE.get(entity);
            Event.Builder e = Event.newBuilder()
                    .setType("entity.damaged")
                    .setSource(EntityMapper.ref(entity))
                    .putData("amount", Values.of((double) amount))
                    .putData("cause", Values.of(damageType(source)))
                    .putData("health", Values.of((double) entity.getHealth()))
                    .putData("type", Values.of(EntityMapper.typeId(entity)));
            if (before != null) {
                e.putData("health_lost", Values.of((double) Math.max(0.0F, before - entity.getHealth())));
            }
            Entity attacker = source.getEntity();
            if (attacker != null) {
                e.setTarget(EntityMapper.ref(attacker));
                e.putData("attacker_type", Values.of(EntityMapper.typeId(attacker)));
            }
            Entity direct = source.getDirectEntity();
            if (direct != null && direct != attacker) {
                e.putData("direct", Values.of(direct.getStringUUID()));
                e.putData("direct_type", Values.of(EntityMapper.typeId(direct)));
            }
            ServerEvents.emit(e);
        }
        if (depth <= 0) {
            HEALTH_BEFORE.remove(entity);
            Event.Builder death = PENDING_DEATH.remove(entity);
            if (death != null) {
                ServerEvents.emit(death);
            }
        }
    }

    /** LivingEntity#die / ServerPlayer#die (lado servidor). */
    public static synchronized void onDied(LivingEntity entity, DamageSource source) {
        if (!DIED_THIS_TICK.add(entity) || !ServerRuntime.wantsEvents()) {
            return;
        }
        Event.Builder e = Event.newBuilder()
                .setType("entity.died")
                .setSource(EntityMapper.ref(entity))
                .putData("cause", Values.of(damageType(source)))
                .putData("type", Values.of(EntityMapper.typeId(entity)));
        Entity killer = entity.getKillCredit();
        if (killer == null) {
            killer = source.getEntity();
        }
        if (killer != null) {
            e.setTarget(EntityMapper.ref(killer));
            e.putData("killer_type", Values.of(EntityMapper.typeId(killer)));
        }
        if (HURT_DEPTH.containsKey(entity)) {
            PENDING_DEATH.put(entity, e);
        } else {
            ServerEvents.emit(e);
        }
    }

    /** Mob#setTarget mudou o alvo (lado servidor). */
    public static void onTargetChanged(Mob mob, LivingEntity oldTarget, LivingEntity newTarget) {
        if (!ServerRuntime.wantsEvents()) {
            return;
        }
        Event.Builder e = Event.newBuilder()
                .setType("entity.target_changed")
                .setSource(EntityMapper.ref(mob))
                .putData("type", Values.of(EntityMapper.typeId(mob)));
        if (newTarget != null) {
            e.setTarget(EntityMapper.ref(newTarget));
            e.putData("target_type", Values.of(EntityMapper.typeId(newTarget)));
        } else {
            e.setTarget(EntityRef.newBuilder().setGame(EntityMapper.GAME).setSession(ServerRuntime.sessionId()));
        }
        if (oldTarget != null) {
            e.putData("previous", Values.of(oldTarget.getStringUUID()));
        }
        ServerEvents.emit(e);
    }

    /** Mensagem de chat de um jogador, transmitida pelo servidor. */
    public static void onPlayerChat(ServerPlayer player, String message) {
        if (!ServerRuntime.wantsEvents()) {
            return;
        }
        ServerEvents.emit(Event.newBuilder()
                .setType("player.chat")
                .setSource(EntityMapper.ref(player))
                .putData("message", Values.of(message))
                .putData("name", Values.of(player.getName().getString())));
    }

    /** Fim do tick: solta mortes pendentes e limpa o estado por tick. */
    public static synchronized void endOfTick() {
        if (!PENDING_DEATH.isEmpty()) {
            for (Event.Builder death : PENDING_DEATH.values()) {
                ServerEvents.emit(death);
            }
            PENDING_DEATH.clear();
        }
        HURT_DEPTH.clear();
        HEALTH_BEFORE.clear();
        DIED_THIS_TICK.clear();
    }

    public static synchronized void clear() {
        PENDING_DEATH.clear();
        HURT_DEPTH.clear();
        HEALTH_BEFORE.clear();
        DIED_THIS_TICK.clear();
    }

    /** Id do tipo de dano, ex.: "minecraft:player_attack". */
    public static String damageType(DamageSource source) {
        return source.typeHolder().unwrapKey()
                .map(key -> key.identifier().toString())
                .orElseGet(source::getMsgId);
    }
}
