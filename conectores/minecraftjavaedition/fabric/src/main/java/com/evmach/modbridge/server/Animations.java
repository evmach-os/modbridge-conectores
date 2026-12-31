package com.evmach.modbridge.server;

import java.util.Iterator;
import java.util.Locale;
import java.util.Map;
import java.util.UUID;
import java.util.concurrent.ConcurrentHashMap;

import net.minecraft.network.protocol.game.ClientboundHurtAnimationPacket;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.InteractionHand;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.LivingEntity;
import net.minecraft.world.entity.Pose;
import net.minecraft.world.entity.TamableAnimal;
import net.minecraft.world.entity.animal.Animal;
import net.minecraft.world.entity.npc.villager.Villager;
import net.minecraft.world.entity.raid.Raider;
import net.minecraft.world.item.component.SwingAnimation;

/**
 * Animações genéricas ("swing", "hurt", "jump", "sit", "celebrate"...) mapeadas para o que o
 * Minecraft vanilla sabe mostrar. O nome atual fica em {@code EntityState.animation} durante a
 * duração pedida. Só na thread do servidor.
 */
public final class Animations {
    private enum Kind { ONE_SHOT, PERSISTENT, LABEL }

    private static final class State {
        final String name;
        final Kind kind;
        final boolean loop;
        final long untilTick;
        long nextTrigger;

        State(String name, Kind kind, boolean loop, long untilTick, long nextTrigger) {
            this.name = name;
            this.kind = kind;
            this.loop = loop;
            this.untilTick = untilTick;
            this.nextTrigger = nextTrigger;
        }
    }

    private static final long DEFAULT_ONE_SHOT_TICKS = 20L;
    private static final Map<UUID, State> STATES = new ConcurrentHashMap<>();

    private Animations() {
    }

    /** Nome da animação atual da entidade, ou "" se nenhuma. */
    public static String current(Entity entity) {
        State s = STATES.get(entity.getUUID());
        return s == null ? "" : s.name;
    }

    /**
     * Toca uma animação. Retorna true se o jogo tem um efeito visual para ela (senão só o nome é
     * registrado em EntityState.animation). "stop", "none", "stand" ou vazio encerram a atual.
     */
    public static boolean play(MinecraftServer server, Entity entity, String animation, boolean loop, long durationMs) {
        String name = normalize(animation);
        stop(entity);
        if (name.isEmpty() || name.equals("stop") || name.equals("none") || name.equals("idle")
                || name.equals("stand")) {
            return true;
        }
        long now = server.getTickCount();
        Kind kind = kindOf(name);
        long until;
        if (durationMs > 0L) {
            until = now + Math.max(1L, (durationMs + 49L) / 50L);
        } else if (loop || kind == Kind.PERSISTENT) {
            until = Long.MAX_VALUE;
        } else {
            until = now + DEFAULT_ONE_SHOT_TICKS;
        }
        boolean supported = start(entity, name, kind);
        STATES.put(entity.getUUID(), new State(name, kind, loop, until, now + period(name)));
        return supported;
    }

    /** Encerra a animação atual (desfaz poses persistentes como "sit"). */
    public static void stop(Entity entity) {
        State s = STATES.remove(entity.getUUID());
        if (s != null && s.kind == Kind.PERSISTENT) {
            end(entity, s.name);
        }
    }

    /** Expira animações e repete as de "loop". Chamado uma vez por tick do servidor. */
    public static void tick(MinecraftServer server) {
        if (STATES.isEmpty()) {
            return;
        }
        long now = server.getTickCount();
        Iterator<Map.Entry<UUID, State>> it = STATES.entrySet().iterator();
        while (it.hasNext()) {
            Map.Entry<UUID, State> entry = it.next();
            State s = entry.getValue();
            Entity entity = EntityMapper.find(server, entry.getKey().toString());
            if (entity == null || entity.isRemoved()) {
                it.remove();
                continue;
            }
            if (now >= s.untilTick) {
                it.remove();
                if (s.kind == Kind.PERSISTENT) {
                    end(entity, s.name);
                }
                continue;
            }
            if (s.loop && s.kind == Kind.ONE_SHOT && now >= s.nextTrigger) {
                start(entity, s.name, s.kind);
                s.nextTrigger = now + period(s.name);
            }
        }
    }

    public static void clear() {
        STATES.clear();
    }

    // ----------------------------------------------------------------

    private static String normalize(String name) {
        return name == null ? "" : name.trim().toLowerCase(Locale.ROOT).replace('-', '_').replace(' ', '_');
    }

    private static Kind kindOf(String name) {
        switch (name) {
            case "swing", "attack", "punch", "wave", "swing_main", "swing_offhand", "hurt", "jump", "love",
                 "heart", "angry", "happy", "poof":
                return Kind.ONE_SHOT;
            case "sit", "crouch", "sneak", "celebrate":
                return Kind.PERSISTENT;
            default:
                return Kind.LABEL;
        }
    }

    /** Intervalo (ticks) entre repetições de uma animação em loop. */
    private static long period(String name) {
        switch (name) {
            case "jump":
                return 5L;
            case "love", "heart", "angry", "happy", "poof":
                return 20L;
            default:
                return 10L;
        }
    }

    private static boolean start(Entity entity, String name, Kind kind) {
        if (!(entity.level() instanceof ServerLevel level)) {
            return false;
        }
        switch (name) {
            case "swing", "attack", "punch", "wave", "swing_main":
                if (entity instanceof LivingEntity living) {
                    living.swing(InteractionHand.MAIN_HAND, SwingAnimation.DEFAULT, false);
                    return true;
                }
                return false;
            case "swing_offhand":
                if (entity instanceof LivingEntity living) {
                    living.swing(InteractionHand.OFF_HAND, SwingAnimation.DEFAULT, false);
                    return true;
                }
                return false;
            case "hurt":
                if (entity instanceof LivingEntity living) {
                    level.getChunkSource().sendToTrackingPlayers(entity, new ClientboundHurtAnimationPacket(living));
                    return true;
                }
                return false;
            case "jump":
                if (entity instanceof LivingEntity living) {
                    if (living.onGround()) {
                        living.jumpFromGround();
                    }
                    return true;
                }
                return false;
            case "love", "heart":
                if (entity instanceof Animal) {
                    level.broadcastEntityEvent(entity, (byte) 18);
                    return true;
                }
                if (entity instanceof Villager) {
                    level.broadcastEntityEvent(entity, (byte) 12);
                    return true;
                }
                return false;
            case "angry":
                if (entity instanceof Villager) {
                    level.broadcastEntityEvent(entity, (byte) 13);
                    return true;
                }
                return false;
            case "happy":
                if (entity instanceof Villager) {
                    level.broadcastEntityEvent(entity, (byte) 14);
                    return true;
                }
                return false;
            case "poof":
                if (entity instanceof LivingEntity) {
                    level.broadcastEntityEvent(entity, (byte) 60);
                    return true;
                }
                return false;
            case "sit":
                if (entity instanceof TamableAnimal tamable) {
                    tamable.setInSittingPose(true);
                    return true;
                }
                entity.setPose(Pose.SITTING);
                return true;
            case "crouch", "sneak":
                entity.setShiftKeyDown(true);
                entity.setPose(Pose.CROUCHING);
                return true;
            case "celebrate":
                if (entity instanceof Raider raider) {
                    raider.setCelebrating(true);
                    return true;
                }
                if (entity instanceof Villager) {
                    level.broadcastEntityEvent(entity, (byte) 14);
                    return true;
                }
                if (entity instanceof LivingEntity living) {
                    living.swing(InteractionHand.MAIN_HAND, SwingAnimation.DEFAULT, false);
                    if (living.onGround()) {
                        living.jumpFromGround();
                    }
                    return true;
                }
                return false;
            default:
                return kind != Kind.LABEL;
        }
    }

    private static void end(Entity entity, String name) {
        switch (name) {
            case "sit":
                if (entity instanceof TamableAnimal tamable) {
                    tamable.setInSittingPose(false);
                } else if (entity.getPose() == Pose.SITTING) {
                    entity.setPose(Pose.STANDING);
                }
                break;
            case "crouch", "sneak":
                entity.setShiftKeyDown(false);
                if (entity.getPose() == Pose.CROUCHING) {
                    entity.setPose(Pose.STANDING);
                }
                break;
            case "celebrate":
                if (entity instanceof Raider raider) {
                    raider.setCelebrating(false);
                }
                break;
            default:
                break;
        }
    }
}
