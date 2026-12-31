package com.evmach.modbridge.client.relay;

import java.util.HashMap;
import java.util.HashSet;
import java.util.Iterator;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.Set;

import com.evmach.modbridge.core.Values;
import com.evmach.modbridge.protocol.v1.EntityState;
import com.evmach.modbridge.protocol.v1.Event;
import com.evmach.modbridge.protocol.v1.Side;
import com.evmach.modbridge.protocol.v1.TickSnapshot;
import com.evmach.modbridge.protocol.v1.WorldState;
import com.evmach.modbridge.relay.RelayProtos;
import com.evmach.modbridge.server.EntityMapper;
import com.evmach.modbridge.server.Worlds;

import net.minecraft.client.Minecraft;
import net.minecraft.client.multiplayer.ClientLevel;
import net.minecraft.client.player.LocalPlayer;
import net.minecraft.core.BlockPos;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.LivingEntity;

/**
 * TickSnapshot do lado cliente no relé (CONTRACTS.md §13.5): jogadores e entidades vivas que o cliente
 * conhece ({@code ClientLevel}, naturalmente limitado ao que o jogador vê), no mesmo formato de
 * {@code EntityState} do lado servidor; marca o jogador local ({@code "local"}) e as entidades dele
 * ({@code "own"}, {@code extra.owner}). Deriva {@code entity.spawned}/{@code entity.removed}.
 * Só na thread do cliente.
 */
final class ClientSnapshotBuilder {
    private static final int WORLD_PERIOD_TICKS = 20;
    private static final int MAX_EVENTS_PER_SNAPSHOT = 2048;

    /** id -> assinatura do último estado mandado. */
    private final Map<String, Long> sent = new HashMap<>();
    private String lastWorld;
    private String lastWeather;
    private long ticks;
    private long lastWorldTick = -1_000_000L;

    /** Snapshot deste tick (sem {@code seq}); null se nada mudou (e não é completo). */
    TickSnapshot.Builder build(Minecraft minecraft, ClientLevel level, boolean full, List<Event> queuedEvents,
            Set<String> owned) {
        if (full) {
            sent.clear();
            lastWorld = null;
            lastWeather = null;
            lastWorldTick = -1_000_000L;
        }
        ticks++;
        LocalPlayer me = minecraft.player;
        TickSnapshot.Builder snap = TickSnapshot.newBuilder()
                .setFull(full)
                .setSide(Side.SIDE_CLIENT)
                .setGameTimeMs(level.getGameTime() * Worlds.MS_PER_TICK);

        // ---- entidades
        Set<String> seen = new HashSet<>();
        for (Entity e : level.entitiesForRendering()) {
            if (!(e instanceof LivingEntity) || e.isRemoved()) {
                continue;
            }
            String id = e.getStringUUID();
            if (!seen.add(id)) {
                continue;
            }
            boolean own = owned.contains(id);
            long signature = signature(e, own);
            Long previous = sent.put(id, signature);
            if (previous == null) {
                EntityState state = state(e, me, own);
                snap.addEntities(state);
                if (!full) {
                    snap.addEvents(Event.newBuilder()
                            .setType("entity.spawned")
                            .setTimestampMs(System.currentTimeMillis())
                            .setSource(state.getRef())
                            .setEntity(state)
                            .putData("reason", Values.of(e.tickCount <= 2 ? "spawned" : "entered_range"))
                            .putData("origin", Values.of("client"))
                            .build());
                }
            } else if (previous != signature) {
                snap.addEntities(state(e, me, own));
            }
        }

        // ---- removidas (saíram do alcance do cliente ou sumiram)
        Iterator<Map.Entry<String, Long>> it = sent.entrySet().iterator();
        while (it.hasNext()) {
            String id = it.next().getKey();
            if (seen.contains(id)) {
                continue;
            }
            it.remove();
            snap.addRemoved(id);
            if (!full) {
                snap.addEvents(Event.newBuilder()
                        .setType("entity.removed")
                        .setTimestampMs(System.currentTimeMillis())
                        .setSource(RelayProtos.strip(EntityMapper.ref(id)))
                        .putData("reason", Values.of("out_of_range"))
                        .putData("origin", Values.of("client"))
                        .build());
            }
        }

        // ---- mundo (visão do cliente)
        WorldState world = worldIfChanged(level, full);
        if (world != null) {
            snap.setWorld(world);
        }

        // ---- eventos repassados pelo servidor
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

    private static EntityState state(Entity e, LocalPlayer me, boolean own) {
        EntityState.Builder b = EntityMapper.state(e, false).toBuilder();
        if (e == me) {
            if (!b.getTagsList().contains("local")) {
                b.addTags("local");
            }
        }
        if (own) {
            b.addTags("own");
            if (me != null) {
                b.putExtra("owner", Values.of(me.getStringUUID()));
            }
        }
        b.putExtra("origin", Values.of("client"));
        return RelayProtos.strip(b.build());
    }

    /** Assinatura barata do que o EntityState mostra (posição, rotação, vida, pose, animação, nome...). */
    private static long signature(Entity e, boolean own) {
        long h = 17L;
        h = h * 31L + Math.round(e.getX() * 100.0);
        h = h * 31L + Math.round(e.getY() * 100.0);
        h = h * 31L + Math.round(e.getZ() * 100.0);
        h = h * 31L + Math.round(e.getYRot() * 2.0F);
        h = h * 31L + Math.round(e.getXRot() * 2.0F);
        h = h * 31L + Math.round(e.getYHeadRot() * 2.0F);
        h = h * 31L + (e.isAlive() ? 1L : 0L) + (e.onGround() ? 2L : 0L) + (own ? 4L : 0L);
        if (e instanceof LivingEntity living) {
            h = h * 31L + Math.round(living.getHealth() * 100.0F);
            h = h * 31L + System.identityHashCode(living.getMainHandItem().getItem());
        }
        h = h * 31L + EntityMapper.pose(e).hashCode();
        h = h * 31L + EntityMapper.animationOf(e).hashCode();
        h = h * 31L + Objects.hashCode(e.getCustomName());
        return h;
    }

    private WorldState worldIfChanged(ClientLevel level, boolean full) {
        String world = Worlds.id(level);
        String weather = Worlds.weather(level);
        boolean send = full || lastWorld == null || !world.equals(lastWorld) || !weather.equals(lastWeather)
                || ticks - lastWorldTick >= WORLD_PERIOD_TICKS;
        if (!send) {
            return null;
        }
        lastWorld = world;
        lastWeather = weather;
        lastWorldTick = ticks;
        long clockTicks = level.getDefaultClockTime();
        BlockPos spawn = level.getRespawnData().pos();
        return WorldState.newBuilder()
                .setWorld(world)
                .setTimeOfDayMs(Math.floorMod(clockTicks, Worlds.DAY_TICKS) * Worlds.MS_PER_TICK)
                .setDayLengthMs(Worlds.DAY_LENGTH_MS)
                .setGameTimeMs(level.getGameTime() * Worlds.MS_PER_TICK)
                .setWeather(weather)
                .setSpawn(com.evmach.modbridge.protocol.v1.Vec3.newBuilder()
                        .setX(spawn.getX() + 0.5)
                        .setY(spawn.getY())
                        .setZ(spawn.getZ() + 0.5))
                .addWorlds(world)
                .putExtra("day", Values.of(Math.floorDiv(clockTicks, Worlds.DAY_TICKS)))
                .putExtra("clock_ticks", Values.of(clockTicks))
                .putExtra("rain_visible", Values.of(level.isRaining()))
                .putExtra("thunder_visible", Values.of(level.isThundering()))
                .putExtra("client_view", Values.of(true))
                .build();
    }
}
