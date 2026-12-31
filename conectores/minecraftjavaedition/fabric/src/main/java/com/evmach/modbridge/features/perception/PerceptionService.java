package com.evmach.modbridge.features.perception;

import com.evmach.modbridge.features.companion.CompanionEntity;
import com.evmach.modbridge.features.companion.CompanionRegistry;
import com.evmach.modbridge.features.util.ProtoValues;
import com.evmach.modbridge.protocol.v1.Command;
import com.evmach.modbridge.protocol.v1.CommandReply;
import com.evmach.modbridge.protocol.v1.CommandResult;
import com.evmach.modbridge.protocol.v1.Event;
import com.evmach.modbridge.protocol.v1.GetPerceptionRequest;
import com.evmach.modbridge.protocol.v1.HeardSound;
import com.evmach.modbridge.protocol.v1.PerceptionParams;
import com.evmach.modbridge.protocol.v1.PerceptionReport;
import com.evmach.modbridge.protocol.v1.ResultCode;
import com.evmach.modbridge.protocol.v1.SeenEntity;
import com.evmach.modbridge.protocol.v1.SetPerceptionParamsRequest;
import com.evmach.modbridge.server.EntityMapper;
import com.evmach.modbridge.server.Results;
import com.evmach.modbridge.server.ServerCommandRouter;
import com.evmach.modbridge.server.ServerEvents;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.HashSet;
import java.util.Iterator;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.TreeMap;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.world.entity.Entity;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;

/**
 * Percepção (visão + audição) por observador, comandos get_perception / set_perception_params e o
 * evento {@code perception.changed}.
 *
 * <p>Observadores acompanhados: todos os companheiros, quem foi consultado nos últimos 60 s e quem
 * teve parâmetros definidos explicitamente (até o servidor parar). A cada 5 ticks recalcula e emite
 * {@code perception.changed} só quando o conjunto de entidades vistas muda ou há sons novos.
 * Tudo na thread do servidor.
 */
public final class PerceptionService {
    private static final Logger LOG = LoggerFactory.getLogger("modbridge-features");

    public static final PerceptionParams DEFAULTS = PerceptionParams.newBuilder()
            .setFovDeg(120.0F)
            .setVisionRangeM(24.0)
            .setHearingRangeM(16.0)
            .setOcclusion(true)
            .setHearingThreshold(0.05F)
            .build();

    private static final int INTERVAL_TICKS = 5;
    private static final long QUERY_TRACK_TICKS = 20L * 60L;

    private static PerceptionParams global = DEFAULTS;
    private static final Map<String, PerceptionParams> PER_OBSERVER = new HashMap<>();
    private static final Map<String, ObserverState> TRACKED = new HashMap<>();

    /** Estado de um observador acompanhado. */
    private static final class ObserverState {
        boolean explicit;
        long expiresAt;
        Set<String> seen = new LinkedHashSet<>();
        long lastSoundSeq;
        final Map<Long, HeardSound> heardCache = new TreeMap<>();
        final Set<Long> notHeard = new HashSet<>();

        void clearCache() {
            this.heardCache.clear();
            this.notHeard.clear();
        }
    }

    private static boolean warned;

    private PerceptionService() {
    }

    public static void register() {
        ServerCommandRouter.register(Command.OpCase.GET_PERCEPTION, PerceptionService::handleGet);
        ServerCommandRouter.register(Command.OpCase.SET_PERCEPTION_PARAMS, PerceptionService::handleSet);
    }

    // ------------------------------------------------------------------ comandos

    private static CommandResult handleGet(MinecraftServer server, Command command) {
        GetPerceptionRequest req = command.getGetPerception();
        Entity observer = resolveObserver(server, req.getObserverId());
        if (observer == null) {
            return req.getObserverId().isEmpty()
                    ? Results.error(ResultCode.RESULT_CODE_NOT_FOUND, "no player online to use as observer")
                    : Results.error(ResultCode.RESULT_CODE_NOT_FOUND, "observer not found: " + req.getObserverId());
        }
        String id = EntityMapper.ref(observer).getId();
        ObserverState st = TRACKED.computeIfAbsent(id, k -> new ObserverState());
        if (!st.explicit) {
            st.expiresAt = Math.max(st.expiresAt, server.getTickCount() + QUERY_TRACK_TICKS);
        }
        return Results.okPerception(report(observer, paramsFor(id), null));
    }

    private static CommandResult handleSet(MinecraftServer server, Command command) {
        SetPerceptionParamsRequest req = command.getSetPerceptionParams();
        if (!req.hasParams()) {
            return Results.error(ResultCode.RESULT_CODE_INVALID_ARGUMENT, "params is required");
        }
        PerceptionParams merged;
        String observerId = req.getObserverId();
        if (observerId.isEmpty()) {
            merged = merge(DEFAULTS, req.getParams());
            global = merged;
            for (ObserverState st : TRACKED.values()) {
                st.clearCache();
            }
        } else {
            Entity observer = EntityMapper.find(server, observerId);
            if (observer == null) {
                return Results.error(ResultCode.RESULT_CODE_NOT_FOUND, "observer not found: " + observerId);
            }
            String id = EntityMapper.ref(observer).getId();
            merged = merge(global, req.getParams());
            PER_OBSERVER.put(id, merged);
            ObserverState st = TRACKED.computeIfAbsent(id, k -> new ObserverState());
            st.explicit = true;
            st.expiresAt = Long.MAX_VALUE;
            st.clearCache();
        }
        CommandReply reply = CommandReply.newBuilder()
                .setCode(ResultCode.RESULT_CODE_OK)
                .setMessage(observerId.isEmpty() ? "default perception params updated" : "perception params updated")
                .putData("fov_deg", ProtoValues.num(merged.getFovDeg()))
                .putData("vision_range_m", ProtoValues.num(merged.getVisionRangeM()))
                .putData("hearing_range_m", ProtoValues.num(merged.getHearingRangeM()))
                .putData("occlusion", ProtoValues.bool(merged.getOcclusion()))
                .putData("hearing_threshold", ProtoValues.num(merged.getHearingThreshold()))
                .build();
        return Results.ok(reply);
    }

    /**
     * Campos numéricos ≤ 0 mantêm o valor de {@code base} (proto3 não distingue "não enviado" de 0);
     * {@code occlusion} é sempre o valor enviado.
     */
    static PerceptionParams merge(PerceptionParams base, PerceptionParams in) {
        return PerceptionParams.newBuilder()
                .setFovDeg(in.getFovDeg() > 0.0F ? Math.min(360.0F, in.getFovDeg()) : base.getFovDeg())
                .setVisionRangeM(in.getVisionRangeM() > 0.0 ? in.getVisionRangeM() : base.getVisionRangeM())
                .setHearingRangeM(in.getHearingRangeM() > 0.0 ? in.getHearingRangeM() : base.getHearingRangeM())
                .setOcclusion(in.getOcclusion())
                .setHearingThreshold(in.getHearingThreshold() > 0.0F ? Math.min(1.0F, in.getHearingThreshold()) : base.getHearingThreshold())
                .build();
    }

    public static PerceptionParams paramsFor(String observerId) {
        PerceptionParams p = PER_OBSERVER.get(observerId);
        return p != null ? p : global;
    }

    /** observer_id vazio = primeiro jogador conectado. */
    private static Entity resolveObserver(MinecraftServer server, String id) {
        if (id == null || id.isEmpty()) {
            List<ServerPlayer> players = server.getPlayerList().getPlayers();
            return players.isEmpty() ? null : players.get(0);
        }
        return EntityMapper.find(server, id);
    }

    // ------------------------------------------------------------------ cálculo

    /** Relatório completo. {@code st} (opcional) guarda em cache a avaliação de cada som. */
    private static PerceptionReport report(Entity observer, PerceptionParams params, ObserverState st) {
        PerceptionReport.Builder b = PerceptionReport.newBuilder()
                .setObserver(EntityMapper.ref(observer))
                .setParams(params)
                .setTimestampMs(System.currentTimeMillis());
        for (SeenEntity seen : Vision.see(observer, params)) {
            b.addSeen(seen);
        }
        for (SoundRecord r : SoundTracker.snapshot()) {
            HeardSound h;
            if (st == null) {
                h = Hearing.hear(observer, params, r);
            } else if (st.heardCache.containsKey(r.seq())) {
                h = st.heardCache.get(r.seq());
            } else if (st.notHeard.contains(r.seq())) {
                h = null;
            } else {
                h = Hearing.hear(observer, params, r);
                if (h != null) {
                    st.heardCache.put(r.seq(), h);
                } else {
                    st.notHeard.add(r.seq());
                }
            }
            if (h != null) {
                b.addHeard(h);
            }
        }
        return b.build();
    }

    /** A cada tick do servidor: a cada 5 ticks reavalia os observadores acompanhados. */
    public static void tick(MinecraftServer server) {
        long tick = server.getTickCount();
        if (tick % INTERVAL_TICKS != 0L) {
            return;
        }
        // observadores: acompanhados (não expirados) + companheiros
        Map<String, Entity> observers = new LinkedHashMap<>();
        Iterator<Map.Entry<String, ObserverState>> it = TRACKED.entrySet().iterator();
        while (it.hasNext()) {
            Map.Entry<String, ObserverState> e = it.next();
            if (!e.getValue().explicit && e.getValue().expiresAt < tick) {
                it.remove();
                continue;
            }
            Entity entity = EntityMapper.find(server, e.getKey());
            if (entity != null && entity.isAlive()) {
                observers.put(e.getKey(), entity);
            }
        }
        for (CompanionEntity c : CompanionRegistry.ticking()) {
            if (c.isAlive()) {
                observers.putIfAbsent(EntityMapper.ref(c).getId(), c);
            }
        }
        long oldest = SoundTracker.oldestSeq();
        for (Map.Entry<String, Entity> e : observers.entrySet()) {
            String id = e.getKey();
            Entity observer = e.getValue();
            ObserverState st = TRACKED.computeIfAbsent(id, k -> {
                ObserverState s = new ObserverState();
                s.explicit = true; // companheiro: acompanhado enquanto existir (limpo quando some)
                s.expiresAt = Long.MAX_VALUE;
                return s;
            });
            st.heardCache.keySet().removeIf(seq -> seq < oldest);
            st.notHeard.removeIf(seq -> seq < oldest);
            try {
                evaluate(observer, id, st);
            } catch (RuntimeException ex) {
                // não derruba o tick do servidor por causa de um observador
                if (!warned) {
                    warned = true;
                    LOG.warn("[ModBridge] falha ao calcular a percepção de {} (avisado uma vez)", id, ex);
                }
            }
        }
        // companheiros removidos deixam de ser acompanhados (os explícitos via set_perception_params ficam)
        TRACKED.entrySet().removeIf(e -> !observers.containsKey(e.getKey()) && !PER_OBSERVER.containsKey(e.getKey())
                && e.getValue().expiresAt == Long.MAX_VALUE && isGone(server, e.getKey()));
    }

    private static boolean isGone(MinecraftServer server, String id) {
        return EntityMapper.find(server, id) == null;
    }

    private static void evaluate(Entity observer, String id, ObserverState st) {
        PerceptionParams params = paramsFor(id);
        PerceptionReport report = report(observer, params, st);

        Set<String> nowSeen = new LinkedHashSet<>();
        for (SeenEntity s : report.getSeenList()) {
            nowSeen.add(s.getEntity().getId());
        }
        List<String> gained = new ArrayList<>();
        for (String s : nowSeen) {
            if (!st.seen.contains(s)) {
                gained.add(s);
            }
        }
        List<String> lost = new ArrayList<>();
        for (String s : st.seen) {
            if (!nowSeen.contains(s)) {
                lost.add(s);
            }
        }
        List<String> heardNew = new ArrayList<>();
        long maxSeq = st.lastSoundSeq;
        for (Map.Entry<Long, HeardSound> h : st.heardCache.entrySet()) {
            if (h.getKey() > st.lastSoundSeq) {
                heardNew.add(h.getValue().getSound());
                maxSeq = Math.max(maxSeq, h.getKey());
            }
        }
        for (Long seq : st.notHeard) {
            maxSeq = Math.max(maxSeq, seq);
        }
        st.lastSoundSeq = maxSeq;
        st.seen = nowSeen;
        if (gained.isEmpty() && lost.isEmpty() && heardNew.isEmpty()) {
            return;
        }
        Event.Builder e = Event.newBuilder()
                .setType("perception.changed")
                .setTimestampMs(System.currentTimeMillis())
                .setSource(EntityMapper.ref(observer))
                .setPerception(report)
                .putData("gained_seen", ProtoValues.strList(gained))
                .putData("lost_seen", ProtoValues.strList(lost))
                .putData("heard", ProtoValues.strList(heardNew));
        ServerEvents.emit(e);
    }

    public static void clear() {
        global = DEFAULTS;
        PER_OBSERVER.clear();
        TRACKED.clear();
    }
}
