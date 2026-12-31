package com.evmach.modbridge.server;

import java.util.HashMap;
import java.util.HashSet;
import java.util.Iterator;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.Set;

import com.evmach.modbridge.core.Values;
import com.evmach.modbridge.protocol.v1.AiGoal;
import com.evmach.modbridge.protocol.v1.EntityState;
import com.evmach.modbridge.protocol.v1.Event;
import com.evmach.modbridge.protocol.v1.Side;
import com.evmach.modbridge.protocol.v1.TickSnapshot;
import com.evmach.modbridge.protocol.v1.WorldState;

import net.minecraft.network.chat.Component;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.util.Mth;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.LivingEntity;
import net.minecraft.world.entity.Mob;
import net.minecraft.world.item.Item;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.entity.EntityTypeTest;
import net.minecraft.world.phys.AABB;

/**
 * Monta o TickSnapshot do lado servidor: rastreia jogadores, entidades vivas a até
 * {@code modbridge.trackRadius} metros (padrão 64) de algum jogador e todos os companheiros; manda só
 * o que mudou (estado completo da entidade), as entidades que saíram, o mundo quando mudou e os
 * eventos do tick. Deriva entity.spawned, entity.removed e entity.goal_changed do rastreamento.
 */
public final class SnapshotBuilder {
    private static final EntityTypeTest<Entity, LivingEntity> LIVING = EntityTypeTest.forClass(LivingEntity.class);
    private static final double TRACK_RADIUS = doubleProperty("modbridge.trackRadius", 64.0);
    private static final double POSITION_EPSILON = doubleProperty("modbridge.positionEpsilon", 0.01);
    private static final float ROTATION_EPSILON = (float) doubleProperty("modbridge.rotationEpsilon", 0.5);
    private static final int WORLD_PERIOD_TICKS = 20;
    private static final long TIME_JUMP_TICKS = 20L;
    private static final int MAX_EVENTS_PER_SNAPSHOT = 2048;

    /** Último estado mandado de cada entidade rastreada. */
    private static final class Tracked {
        Entity entity;
        double x;
        double y;
        double z;
        float yaw;
        float pitch;
        float headYaw;
        float health;
        float maxHealth;
        boolean alive;
        boolean onGround;
        String target;
        String pose;
        String animation;
        Level level;
        Component customName;
        Item heldItem;
        long goalsSignature;
        Map<String, AiGoal> goals = Map.of();

        void capture(Entity e) {
            entity = e;
            x = e.getX();
            y = e.getY();
            z = e.getZ();
            yaw = e.getYRot();
            pitch = e.getXRot();
            headYaw = e.getYHeadRot();
            alive = e.isAlive();
            onGround = e.onGround();
            target = targetId(e);
            pose = EntityMapper.pose(e);
            animation = EntityMapper.animationOf(e);
            level = e.level();
            customName = e.getCustomName();
            if (e instanceof LivingEntity living) {
                health = living.getHealth();
                maxHealth = living.getMaxHealth();
                heldItem = living.getMainHandItem().getItem();
            }
        }

        boolean changed(Entity e) {
            if (e != entity) {
                return true;
            }
            if (Math.abs(e.getX() - x) > POSITION_EPSILON || Math.abs(e.getY() - y) > POSITION_EPSILON
                    || Math.abs(e.getZ() - z) > POSITION_EPSILON) {
                return true;
            }
            if (angleDelta(e.getYRot(), yaw) > ROTATION_EPSILON || angleDelta(e.getXRot(), pitch) > ROTATION_EPSILON
                    || angleDelta(e.getYHeadRot(), headYaw) > ROTATION_EPSILON) {
                return true;
            }
            if (e.isAlive() != alive || e.onGround() != onGround) {
                return true;
            }
            if (e instanceof LivingEntity living) {
                if (Math.abs(living.getHealth() - health) > 0.001F || Math.abs(living.getMaxHealth() - maxHealth) > 0.001F
                        || living.getMainHandItem().getItem() != heldItem) {
                    return true;
                }
            }
            return !Objects.equals(target, targetId(e))
                    || !pose.equals(EntityMapper.pose(e))
                    || !animation.equals(EntityMapper.animationOf(e))
                    || e.level() != level
                    || !Objects.equals(customName, e.getCustomName());
        }
    }

    private final Map<String, Tracked> tracked = new HashMap<>();
    private String lastWeather;
    private Set<String> lastWorlds;
    private long lastTimeTicks;
    private long lastGameTime;
    private long lastWorldTick = -1_000_000L;

    /**
     * Monta o snapshot deste tick (sem {@code seq}, que o chamador preenche ao enviar).
     * Retorna null se não há nada a mandar (e não é completo).
     */
    public TickSnapshot.Builder build(MinecraftServer server, boolean full, List<Event> queuedEvents) {
        if (full) {
            tracked.clear();
            lastWeather = null;
            lastWorlds = null;
            lastWorldTick = -1_000_000L;
        }
        ServerLevel overworld = server.overworld();
        long tick = server.getTickCount();
        TickSnapshot.Builder snap = TickSnapshot.newBuilder()
                .setFull(full)
                .setSide(Side.SIDE_SERVER)
                .setGameTimeMs(overworld.getGameTime() * Worlds.MS_PER_TICK);

        // ---- entidades
        Map<String, Entity> current = collect(server);
        Set<String> seen = new HashSet<>(current.size() * 2);
        for (Map.Entry<String, Entity> entry : current.entrySet()) {
            String id = entry.getKey();
            Entity e = entry.getValue();
            seen.add(id);
            Tracked t = tracked.get(id);
            Mob mob = e instanceof Mob m ? m : null;
            if (t == null) {
                t = new Tracked();
                t.capture(e);
                if (mob != null) {
                    t.goalsSignature = EntityMapper.goalsSignature(mob);
                    t.goals = goalMap(EntityMapper.goals(mob));
                }
                tracked.put(id, t);
                EntityState state = EntityMapper.state(e, mob != null);
                snap.addEntities(state);
                if (!full) {
                    snap.addEvents(Event.newBuilder()
                            .setType("entity.spawned")
                            .setSession(ServerRuntime.sessionId())
                            .setTimestampMs(System.currentTimeMillis())
                            .setSource(state.getRef())
                            .setEntity(state)
                            .putData("reason", Values.of(e.tickCount <= 2 ? "spawned" : "entered_range"))
                            .build());
                }
                continue;
            }
            boolean goalsChanged = false;
            if (mob != null) {
                long signature = EntityMapper.goalsSignature(mob);
                if (signature != t.goalsSignature) {
                    goalsChanged = true;
                    t.goalsSignature = signature;
                    Map<String, AiGoal> now = goalMap(EntityMapper.goals(mob));
                    diffGoals(snap, mob, t.goals, now);
                    t.goals = now;
                }
            }
            if (goalsChanged || t.changed(e)) {
                t.capture(e);
                snap.addEntities(EntityMapper.state(e, goalsChanged));
            }
        }

        // ---- removidas
        Iterator<Map.Entry<String, Tracked>> it = tracked.entrySet().iterator();
        while (it.hasNext()) {
            Map.Entry<String, Tracked> entry = it.next();
            if (seen.contains(entry.getKey())) {
                continue;
            }
            it.remove();
            snap.addRemoved(entry.getKey());
            if (!full) {
                snap.addEvents(Event.newBuilder()
                        .setType("entity.removed")
                        .setSession(ServerRuntime.sessionId())
                        .setTimestampMs(System.currentTimeMillis())
                        .setSource(EntityMapper.ref(entry.getKey()))
                        .putData("reason", Values.of(removalReason(entry.getValue().entity)))
                        .build());
            }
        }

        // ---- mundo
        WorldState world = worldIfChanged(server, overworld, full, tick);
        if (world != null) {
            snap.setWorld(world);
        }

        // ---- eventos do tick
        if (queuedEvents != null) {
            int room = MAX_EVENTS_PER_SNAPSHOT - snap.getEventsCount();
            for (int i = 0; i < queuedEvents.size() && i < room; i++) {
                snap.addEvents(queuedEvents.get(i));
            }
        }

        if (!full && snap.getEntitiesCount() == 0 && snap.getRemovedCount() == 0 && !snap.hasWorld()
                && snap.getEventsCount() == 0) {
            return null;
        }
        return snap;
    }

    // ----------------------------------------------------------------

    private static Map<String, Entity> collect(MinecraftServer server) {
        Map<String, Entity> out = new LinkedHashMap<>();
        double radiusSq = TRACK_RADIUS * TRACK_RADIUS;
        for (ServerLevel level : server.getAllLevels()) {
            List<ServerPlayer> players = level.players();
            for (ServerPlayer p : players) {
                out.put(p.getStringUUID(), p);
            }
            if (TRACK_RADIUS > 0.0) {
                for (ServerPlayer p : players) {
                    AABB box = p.getBoundingBox().inflate(TRACK_RADIUS);
                    for (LivingEntity e : level.getEntities(LIVING, box, x -> true)) {
                        if (e.distanceToSqr(p) <= radiusSq) {
                            out.putIfAbsent(e.getStringUUID(), e);
                        }
                    }
                }
            }
            for (Entity e : level.getAllEntities()) {
                if (EntityMapper.isCompanion(e)) {
                    out.putIfAbsent(e.getStringUUID(), e);
                }
            }
        }
        return out;
    }

    private WorldState worldIfChanged(MinecraftServer server, ServerLevel overworld, boolean full, long tick) {
        String weather = Worlds.weather(overworld);
        Set<String> worlds = new HashSet<>();
        for (ServerLevel level : server.getAllLevels()) {
            worlds.add(Worlds.id(level));
        }
        long timeTicks = Worlds.clockTicks(overworld);
        long gameTime = overworld.getGameTime();
        boolean send = full || lastWeather == null || !weather.equals(lastWeather) || !worlds.equals(lastWorlds)
                || tick - lastWorldTick >= WORLD_PERIOD_TICKS;
        if (!send) {
            long expected = lastTimeTicks + (gameTime - lastGameTime);
            send = Math.abs(timeTicks - expected) > TIME_JUMP_TICKS;
        }
        if (!send) {
            return null;
        }
        lastWeather = weather;
        lastWorlds = worlds;
        lastTimeTicks = timeTicks;
        lastGameTime = gameTime;
        lastWorldTick = tick;
        return Worlds.state(server, overworld);
    }

    private static Map<String, AiGoal> goalMap(List<AiGoal> goals) {
        Map<String, AiGoal> map = new LinkedHashMap<>();
        for (AiGoal g : goals) {
            String selector = g.getExtraMap().containsKey("selector") ? g.getExtraMap().get("selector").getStringValue() : "goal";
            map.put(selector + ":" + g.getName() + "#" + g.getPriority(), g);
        }
        return map;
    }

    private static void diffGoals(TickSnapshot.Builder snap, Mob mob, Map<String, AiGoal> before,
            Map<String, AiGoal> after) {
        for (Map.Entry<String, AiGoal> entry : after.entrySet()) {
            AiGoal now = entry.getValue();
            AiGoal old = before.get(entry.getKey());
            boolean wasRunning = old != null && old.getRunning();
            if (now.getRunning() != wasRunning) {
                snap.addEvents(goalEvent(mob, now, now.getRunning()));
            }
        }
        for (Map.Entry<String, AiGoal> entry : before.entrySet()) {
            if (!after.containsKey(entry.getKey()) && entry.getValue().getRunning()) {
                snap.addEvents(goalEvent(mob, entry.getValue(), false));
            }
        }
    }

    private static Event goalEvent(Mob mob, AiGoal goal, boolean running) {
        Event.Builder e = Event.newBuilder()
                .setType("entity.goal_changed")
                .setSession(ServerRuntime.sessionId())
                .setTimestampMs(System.currentTimeMillis())
                .setSource(EntityMapper.ref(mob))
                .putData("goal", Values.of(goal.getName()))
                .putData("running", Values.of(running))
                .putData("priority", Values.of((long) goal.getPriority()));
        if (goal.getExtraMap().containsKey("selector")) {
            e.putData("selector", goal.getExtraMap().get("selector"));
        }
        return e.build();
    }

    private static String targetId(Entity e) {
        if (e instanceof Mob mob) {
            LivingEntity target = mob.getTarget();
            return target == null ? null : target.getStringUUID();
        }
        return null;
    }

    private static String removalReason(Entity e) {
        if (e == null) {
            return "out_of_range";
        }
        if (!e.isRemoved()) {
            return "out_of_range";
        }
        Entity.RemovalReason reason = e.getRemovalReason();
        if (reason == null) {
            return "removed";
        }
        switch (reason) {
            case KILLED:
                return "killed";
            case DISCARDED:
                return "discarded";
            case CHANGED_DIMENSION:
                return "changed_dimension";
            case UNLOADED_TO_CHUNK:
            case UNLOADED_WITH_PLAYER:
                return "unloaded";
            default:
                return reason.name().toLowerCase(java.util.Locale.ROOT);
        }
    }

    private static float angleDelta(float a, float b) {
        return Math.abs(Mth.wrapDegrees(a - b));
    }

    private static double doubleProperty(String name, double fallback) {
        String raw = System.getProperty(name);
        if (raw == null || raw.isBlank()) {
            return fallback;
        }
        try {
            return Double.parseDouble(raw.trim());
        } catch (NumberFormatException e) {
            return fallback;
        }
    }
}
