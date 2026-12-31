package com.evmach.modbridge.server;

import java.util.Iterator;
import java.util.Map;
import java.util.UUID;
import java.util.concurrent.ConcurrentHashMap;

import net.minecraft.server.MinecraftServer;
import net.minecraft.util.Mth;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.LivingEntity;
import net.minecraft.world.entity.Mob;
import net.minecraft.world.phys.Vec3;

/**
 * Ordens contínuas dadas a NPCs (seguir, ir até, olhar para), reaplicadas a cada tick do servidor
 * porque os goals vanilla disputam a navegação e o olhar. Só na thread do servidor.
 */
public final class NpcOrders {
    private static final int FOLLOW_REPATH_TICKS = 10;
    private static final int MOVE_CHECK_TICKS = 10;
    private static final int MOVE_MAX_ATTEMPTS = 8;
    private static final long MOVE_TIMEOUT_TICKS = 20L * 60L;
    /** Por quanto tempo um look_at fica valendo (o LookControl vanilla esquece o alvo a cada tick). */
    public static final long LOOK_TICKS = 60L;

    private static final class Follow {
        final UUID target;
        final double minDistance;
        final double maxDistance;
        final double speed;
        long nextRepath;
        boolean holding;

        Follow(UUID target, double minDistance, double maxDistance, double speed) {
            this.target = target;
            this.minDistance = minDistance;
            this.maxDistance = maxDistance;
            this.speed = speed;
        }
    }

    private static final class MoveTo {
        final Vec3 destination;
        final double speed;
        final int accuracy;
        final double arriveDistance;
        final long deadline;
        long nextCheck;
        int attempts;

        MoveTo(Vec3 destination, double speed, int accuracy, double arriveDistance, long deadline, long nextCheck) {
            this.destination = destination;
            this.speed = speed;
            this.accuracy = accuracy;
            this.arriveDistance = arriveDistance;
            this.deadline = deadline;
            this.nextCheck = nextCheck;
        }
    }

    private static final class LookAt {
        final Vec3 position;
        final UUID target;
        final long until;

        LookAt(Vec3 position, UUID target, long until) {
            this.position = position;
            this.target = target;
            this.until = until;
        }
    }

    private static final Map<UUID, Follow> FOLLOW = new ConcurrentHashMap<>();
    private static final Map<UUID, MoveTo> MOVE = new ConcurrentHashMap<>();
    private static final Map<UUID, LookAt> LOOK = new ConcurrentHashMap<>();

    private NpcOrders() {
    }

    // ---------------------------------------------------------------- ordens

    /** Começa a seguir {@code target}. Retorna true se já conseguiu traçar um caminho. */
    public static boolean follow(MinecraftServer server, Mob mob, Entity target, double minDistance, double maxDistance,
            double speed) {
        MOVE.remove(mob.getUUID());
        Follow f = new Follow(target.getUUID(), Math.max(0.0, minDistance), Math.max(0.0, maxDistance), speed);
        FOLLOW.put(mob.getUUID(), f);
        f.nextRepath = server.getTickCount() + FOLLOW_REPATH_TICKS;
        if (mob.distanceTo(target) <= f.minDistance) {
            return true;
        }
        return mob.getNavigation().moveTo(target, speed);
    }

    public static boolean stopFollow(Mob mob) {
        Follow f = FOLLOW.remove(mob.getUUID());
        if (f != null) {
            mob.getNavigation().stop();
        }
        return f != null;
    }

    public static boolean isFollowing(Entity mob) {
        return FOLLOW.containsKey(mob.getUUID());
    }

    /** Vai até a posição. Retorna true se o jogo encontrou um caminho. */
    public static boolean moveTo(MinecraftServer server, Mob mob, Vec3 destination, double speed, double stopDistance) {
        FOLLOW.remove(mob.getUUID());
        int accuracy = (int) Math.max(0L, Math.round(stopDistance));
        double arrive = Math.max(1.0, stopDistance + 0.75);
        long now = server.getTickCount();
        MoveTo order = new MoveTo(destination, speed, accuracy, arrive, now + MOVE_TIMEOUT_TICKS, now + MOVE_CHECK_TICKS);
        boolean found = mob.getNavigation().moveTo(destination.x, destination.y, destination.z, accuracy, speed);
        order.attempts = 1;
        MOVE.put(mob.getUUID(), order);
        return found;
    }

    /** Olha para uma posição ou entidade por {@link #LOOK_TICKS} ticks. */
    public static void lookAt(MinecraftServer server, LivingEntity entity, Vec3 position, Entity target) {
        LookAt order = new LookAt(position, target == null ? null : target.getUUID(),
                server.getTickCount() + LOOK_TICKS);
        LOOK.put(entity.getUUID(), order);
        applyLook(entity, order, target);
    }

    /** Remove todas as ordens de movimento de uma entidade (follow e move_to). */
    public static void clearMovement(Entity entity) {
        FOLLOW.remove(entity.getUUID());
        MOVE.remove(entity.getUUID());
    }

    public static void clear() {
        FOLLOW.clear();
        MOVE.clear();
        LOOK.clear();
    }

    // ---------------------------------------------------------------- tick

    public static void tick(MinecraftServer server) {
        long now = server.getTickCount();
        tickFollow(server, now);
        tickMove(server, now);
        tickLook(server, now);
    }

    private static void tickFollow(MinecraftServer server, long now) {
        if (FOLLOW.isEmpty()) {
            return;
        }
        Iterator<Map.Entry<UUID, Follow>> it = FOLLOW.entrySet().iterator();
        while (it.hasNext()) {
            Map.Entry<UUID, Follow> entry = it.next();
            Follow f = entry.getValue();
            Entity self = EntityMapper.find(server, entry.getKey().toString());
            if (!(self instanceof Mob mob) || !mob.isAlive()) {
                it.remove();
                continue;
            }
            Entity target = EntityMapper.find(server, f.target.toString());
            if (target == null || !target.isAlive()) {
                it.remove();
                mob.getNavigation().stop();
                continue;
            }
            if (target.level() != mob.level()) {
                // Outra dimensão: espera o alvo voltar (ou um novo comando).
                continue;
            }
            double distance = mob.distanceTo(target);
            if (f.maxDistance > 0.0 && distance > f.maxDistance) {
                mob.getNavigation().stop();
                mob.teleportTo(target.getX(), target.getY(), target.getZ());
                f.nextRepath = now + FOLLOW_REPATH_TICKS;
                continue;
            }
            if (distance <= f.minDistance) {
                if (!f.holding) {
                    mob.getNavigation().stop();
                    f.holding = true;
                }
                mob.getLookControl().setLookAt(target);
                continue;
            }
            f.holding = false;
            if (now >= f.nextRepath || mob.getNavigation().isDone()) {
                mob.getNavigation().moveTo(target, f.speed);
                f.nextRepath = now + FOLLOW_REPATH_TICKS;
            }
        }
    }

    private static void tickMove(MinecraftServer server, long now) {
        if (MOVE.isEmpty()) {
            return;
        }
        Iterator<Map.Entry<UUID, MoveTo>> it = MOVE.entrySet().iterator();
        while (it.hasNext()) {
            Map.Entry<UUID, MoveTo> entry = it.next();
            MoveTo m = entry.getValue();
            if (now < m.nextCheck) {
                continue;
            }
            m.nextCheck = now + MOVE_CHECK_TICKS;
            Entity self = EntityMapper.find(server, entry.getKey().toString());
            if (!(self instanceof Mob mob) || !mob.isAlive() || now >= m.deadline) {
                it.remove();
                continue;
            }
            if (mob.position().distanceTo(m.destination) <= m.arriveDistance) {
                it.remove();
                continue;
            }
            if (mob.getNavigation().isDone()) {
                if (m.attempts >= MOVE_MAX_ATTEMPTS) {
                    it.remove();
                    continue;
                }
                m.attempts++;
                mob.getNavigation().moveTo(m.destination.x, m.destination.y, m.destination.z, m.accuracy, m.speed);
            }
        }
    }

    private static void tickLook(MinecraftServer server, long now) {
        if (LOOK.isEmpty()) {
            return;
        }
        Iterator<Map.Entry<UUID, LookAt>> it = LOOK.entrySet().iterator();
        while (it.hasNext()) {
            Map.Entry<UUID, LookAt> entry = it.next();
            LookAt order = entry.getValue();
            Entity self = EntityMapper.find(server, entry.getKey().toString());
            if (!(self instanceof LivingEntity living) || !living.isAlive() || now >= order.until) {
                it.remove();
                continue;
            }
            Entity target = null;
            if (order.target != null) {
                target = EntityMapper.find(server, order.target.toString());
                if (target == null) {
                    it.remove();
                    continue;
                }
            }
            applyLook(living, order, target);
        }
    }

    private static void applyLook(LivingEntity entity, LookAt order, Entity target) {
        Vec3 point = target != null ? target.getEyePosition() : order.position;
        if (point == null) {
            return;
        }
        if (entity instanceof Mob mob) {
            if (target != null) {
                mob.getLookControl().setLookAt(target);
            } else {
                mob.getLookControl().setLookAt(point.x, point.y, point.z);
            }
        }
        // Também gira a cabeça direto: os goals vanilla podem sobrescrever o LookControl no tick seguinte.
        Vec3 eye = entity.getEyePosition();
        double dx = point.x - eye.x;
        double dy = point.y - eye.y;
        double dz = point.z - eye.z;
        double horizontal = Math.sqrt(dx * dx + dz * dz);
        if (horizontal < 1.0e-4 && Math.abs(dy) < 1.0e-4) {
            return;
        }
        float yaw = (float) (Mth.atan2(dz, dx) * (180.0 / Math.PI)) - 90.0F;
        float pitch = (float) (-(Mth.atan2(dy, horizontal) * (180.0 / Math.PI)));
        entity.setYHeadRot(Mth.wrapDegrees(yaw));
        entity.setXRot(Math.max(-90.0F, Math.min(90.0F, pitch)));
    }
}
