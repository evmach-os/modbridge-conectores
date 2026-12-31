package com.evmach.modbridge.features.perception;

import com.evmach.modbridge.features.util.ProtoValues;
import com.evmach.modbridge.protocol.v1.Event;
import com.evmach.modbridge.server.EntityMapper;
import com.evmach.modbridge.server.ServerEvents;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Holder;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.sounds.SoundEvent;
import net.minecraft.sounds.SoundSource;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.LivingEntity;
import net.minecraft.world.phys.AABB;
import net.minecraft.world.phys.Vec3;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;

/**
 * Sons tocados no servidor (interceptados em {@code ServerLevel.playSeededSound}): buffer circular
 * dos últimos ~3 s (máx. 512) para a audição, e eventos {@code sound.played} (deduplicados,
 * limitados por tick, só sons a até 48 m de algum jogador).
 */
public final class SoundTracker {
    private static final Logger LOG = LoggerFactory.getLogger("modbridge-features");

    public static final int CAPACITY = 512;
    public static final long RETENTION_TICKS = 60L;
    private static final double EVENT_RANGE = 48.0;
    private static final int MAX_EVENTS_PER_TICK = 32;
    private static final long DEDUPE_TICKS = 10L;

    private static final ArrayDeque<SoundRecord> BUFFER = new ArrayDeque<>();
    private static final ArrayDeque<SoundRecord> PENDING = new ArrayDeque<>();
    private static final Map<String, Long> LAST_EMITTED = new HashMap<>();
    private static long nextSeq = 1L;
    private static boolean warned;

    private SoundTracker() {
    }

    /** Chamado pelos mixins de ServerLevel. {@code sourceEntity} pode ser null. */
    public static void record(ServerLevel level, Entity except, Entity sourceEntity, double x, double y, double z,
                              Holder<SoundEvent> sound, SoundSource source, float volume) {
        try {
            Entity emitter = sourceEntity != null ? sourceEntity : (except != null ? except : findEmitter(level, x, y, z));
            long tick = level.getServer().getTickCount();
            synchronized (SoundTracker.class) {
                SoundRecord r = new SoundRecord(nextSeq++, level.dimension(), soundId(sound), new Vec3(x, y, z), volume,
                        category(source), emitter, System.currentTimeMillis(), tick);
                BUFFER.addLast(r);
                while (BUFFER.size() > CAPACITY) {
                    BUFFER.removeFirst();
                }
                if (PENDING.size() < CAPACITY) {
                    PENDING.addLast(r);
                }
            }
        } catch (RuntimeException e) {
            if (!warned) {
                warned = true;
                LOG.warn("[ModBridge] falha ao registrar som (avisado uma vez)", e);
            }
        }
    }

    /** Sons dos últimos ~3 s, do mais antigo ao mais novo. */
    public static synchronized List<SoundRecord> snapshot() {
        return new ArrayList<>(BUFFER);
    }

    /** Menor seq ainda no buffer (0 se vazio). */
    public static synchronized long oldestSeq() {
        SoundRecord first = BUFFER.peekFirst();
        return first == null ? 0L : first.seq();
    }

    /** Descarta sons velhos e emite os eventos sound.played pendentes. Uma vez por tick. */
    public static void tick(MinecraftServer server) {
        long tick = server.getTickCount();
        List<SoundRecord> batch;
        synchronized (SoundTracker.class) {
            while (!BUFFER.isEmpty() && BUFFER.peekFirst().tick() < tick - RETENTION_TICKS) {
                BUFFER.removeFirst();
            }
            batch = new ArrayList<>(PENDING);
            PENDING.clear();
        }
        if (tick % 100L == 0L) {
            LAST_EMITTED.values().removeIf(t -> tick - t > DEDUPE_TICKS);
        }
        int emitted = 0;
        for (SoundRecord r : batch) {
            if (emitted >= MAX_EVENTS_PER_TICK) {
                break;
            }
            ServerLevel level = server.getLevel(r.dimension());
            if (level == null || !anyPlayerNear(level, r.position())) {
                continue;
            }
            String key = r.dimension().identifier() + "|" + r.sound() + "|" + BlockPos.containing(r.position()).asLong();
            Long last = LAST_EMITTED.get(key);
            if (last != null && tick - last < DEDUPE_TICKS) {
                continue;
            }
            LAST_EMITTED.put(key, tick);
            Event.Builder e = Event.newBuilder()
                    .setType("sound.played")
                    .setTimestampMs(r.timestampMs())
                    .putData("sound", ProtoValues.str(r.sound()))
                    .putData("position", ProtoValues.vec3(r.position()))
                    .putData("volume", ProtoValues.num(r.volume()))
                    .putData("category", ProtoValues.str(r.category()))
                    // Dimensão do som: o relé multiplayer só repassa sons do mundo em que o jogador está.
                    .putData("world", ProtoValues.str(r.dimension().identifier().toString()));
            if (r.source() != null) {
                e.setSource(EntityMapper.ref(r.source()));
            }
            ServerEvents.emit(e);
            emitted++;
        }
    }

    public static synchronized void clear() {
        BUFFER.clear();
        PENDING.clear();
        LAST_EMITTED.clear();
    }

    // ------------------------------------------------------------------ auxiliares

    private static boolean anyPlayerNear(ServerLevel level, Vec3 pos) {
        double r2 = EVENT_RANGE * EVENT_RANGE;
        for (ServerPlayer p : level.players()) {
            if (p.distanceToSqr(pos) <= r2) {
                return true;
            }
        }
        return false;
    }

    /** Sons de mobs são tocados na posição dos pés do emissor: acha quem está exatamente ali. */
    private static Entity findEmitter(ServerLevel level, double x, double y, double z) {
        AABB box = new AABB(x - 0.1, y - 0.1, z - 0.1, x + 0.1, y + 0.1, z + 0.1);
        LivingEntity best = null;
        double bestD = 0.01;
        for (LivingEntity e : level.getEntitiesOfClass(LivingEntity.class, box)) {
            double d = e.distanceToSqr(x, y, z);
            if (d <= bestD) {
                best = e;
                bestD = d;
            }
        }
        return best;
    }

    static String soundId(Holder<SoundEvent> sound) {
        try {
            return sound.value().location().toString();
        } catch (RuntimeException e) {
            return sound.unwrapKey().map(k -> k.identifier().toString()).orElse("unknown");
        }
    }

    /** SoundSource do Minecraft -> categoria genérica do protocolo. */
    static String category(SoundSource source) {
        if (source == null) {
            return "master";
        }
        return switch (source) {
            case HOSTILE -> "hostile";
            case NEUTRAL -> "neutral";
            case PLAYERS -> "player";
            case AMBIENT -> "ambient";
            case BLOCKS -> "block";
            case MUSIC -> "music";
            case RECORDS -> "record";
            case WEATHER -> "weather";
            case VOICE -> "voice";
            case UI -> "ui";
            case MASTER -> "master";
        };
    }
}
