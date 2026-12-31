package com.evmach.modbridge.server.relay;

import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.UUID;
import java.util.concurrent.TimeUnit;

import com.evmach.modbridge.core.Log;
import com.evmach.modbridge.features.util.ProtoValues;
import com.evmach.modbridge.protocol.v1.CommandReply;
import com.evmach.modbridge.protocol.v1.CommandResult;
import com.evmach.modbridge.protocol.v1.CompanionVoiceChunk;
import com.evmach.modbridge.protocol.v1.McRelay;
import com.evmach.modbridge.protocol.v1.McVoice;
import com.evmach.modbridge.protocol.v1.ResultCode;
import com.evmach.modbridge.server.Results;
import com.google.protobuf.ByteString;

import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.world.entity.Entity;

/**
 * A voz da companheira pelo jogo, lado servidor (protocolo 1.10, CONTRACTS.md §25): confere cada pedaço (tamanho,
 * ritmo, duração, falas ao mesmo tempo) e o repassa ao dono e aos jogadores com o mod que a veem dentro do alcance. O
 * servidor nunca decodifica nem guarda o som. Só na thread do servidor.
 */
public final class VoiceRelay {
    public static final String CODEC = "ima_adpcm";
    public static final int MIN_SAMPLE_RATE = 8_000;
    public static final int MAX_SAMPLE_RATE = 24_000;
    /** Cabeçalho do pedaço: valor de partida, índice do passo e um zero. */
    public static final int HEADER_BYTES = 4;
    /** 1 s a 24 kHz. */
    public static final int MAX_PIECE_BYTES = HEADER_BYTES + MAX_SAMPLE_RATE / 2;
    public static final int MAX_SECONDS = 60;
    public static final double DEFAULT_RANGE_M = 32.0;
    public static final double MAX_RANGE_M = 32.0;

    /** Quanto o som pode chegar adiantado em relação ao tempo real. */
    private static final double MAX_LEAD_SECONDS = 3.0;
    /** Um byte de boca a cada 40 ms de som. */
    private static final double MOUTH_STEP_SECONDS = 0.04;
    private static final int MAX_EMOTION_CHARS = 16;
    private static final int MAX_PER_OWNER = 2;
    private static final int MAX_TOTAL = 8;
    private static final int MAX_STARTS_PER_MINUTE = 40;
    private static final long STALE_NANOS = TimeUnit.SECONDS.toNanos(5);
    /** Folga depois do último som, para um corte ainda valer. */
    private static final double TAIL_SECONDS = 2.0;
    /** Quem se afastou mais que isto além do alcance deixa de receber. */
    private static final double LEAVE_MARGIN_M = 8.0;

    /** O cliente do próprio mundo integrado consegue tocar (escrito pela thread do cliente). */
    public static volatile boolean localClientReady;

    private static final class Stream {
        final long utterance;
        final long id;
        final UUID owner;
        final long startNanos;
        final double range;
        final List<UUID> listeners;
        final boolean ownerHears;
        long lastNanos;
        double seconds;
        long next;
        boolean ended;

        Stream(long utterance, long id, UUID owner, long now, double range, List<UUID> listeners) {
            this.utterance = utterance;
            this.id = id;
            this.owner = owner;
            this.startNanos = now;
            this.lastNanos = now;
            this.range = range;
            this.listeners = listeners;
            this.ownerHears = owner != null && listeners.contains(owner);
        }

        boolean isOver(long now) {
            return ended ? now - startNanos > (long) ((seconds + TAIL_SECONDS) * 1e9) : now - lastNanos > STALE_NANOS;
        }
    }

    /** Companheira -> a fala atual. */
    private static final Map<UUID, Stream> STREAMS = new HashMap<>();
    private static final Map<UUID, ArrayDeque<Long>> STARTS = new HashMap<>();
    private static long nextId = 1L;

    private VoiceRelay() {
    }

    static void clear() {
        STREAMS.clear();
        STARTS.clear();
    }

    /** Um pedaço da fala de {@code companion}; quem pediu já passou pelas permissões ({@link RelayGuard}). */
    public static CommandResult handle(MinecraftServer server, Entity companion, UUID owner, CompanionVoiceChunk v) {
        long now = System.nanoTime();
        STREAMS.values().removeIf(s -> s.isOver(now));
        Stream s = STREAMS.get(companion.getUUID());
        boolean current = s != null && s.utterance == v.getUtterance();

        if (v.getCancel()) {
            if (current) {
                cancel(server, companion, s);
                STREAMS.remove(companion.getUUID());
            }
            return reply(null);
        }
        if (v.getSetVolume()) {
            // Protocolo 1.11: só o volume do que já foi mandado; não conta na sequência. Fala desconhecida: nada a fazer.
            if (!volumeOk(v)) {
                return Results.invalid("voice: volume vai de 0 a 1");
            }
            if (current) {
                send(server, companion, s, McVoice.newBuilder().setSetVolume(true).setVolume(v.getVolume()));
            }
            return reply(current ? s : null);
        }
        String problem = check(v);
        if (problem != null) {
            return Results.invalid("voice: " + problem);
        }
        long seq = Integer.toUnsignedLong(v.getSeq());
        if (current && (s.ended || seq < s.next)) {
            return reply(s); // repetido ou atrasado
        }
        double seconds = v.getData().isEmpty() ? 0.0
                : (v.getData().size() - HEADER_BYTES) * 2.0 / v.getSampleRate();
        if (!current) {
            if (seq != 0L) {
                return Results.unavailable("voice_unknown: a fala não começou ou já foi cortada");
            }
            UUID payer = owner != null ? owner : companion.getUUID();
            if (busy(companion.getUUID(), owner) || !mayStart(payer, now)) {
                return Results.unavailable("voice_busy: falas demais");
            }
            if (s != null && !s.ended) {
                cancel(server, companion, s);
            }
            double range = v.getRangeM() > 0.0 ? Math.min(v.getRangeM(), MAX_RANGE_M) : DEFAULT_RANGE_M;
            s = new Stream(v.getUtterance(), nextId++, owner, now, range, audience(server, companion, owner, range, v));
            STREAMS.put(companion.getUUID(), s);
        }
        if (s.seconds + seconds > MAX_SECONDS) {
            return Results.unavailable("voice_too_long: máximo de " + MAX_SECONDS + " s por fala");
        }
        if (s.seconds + seconds > (now - s.startNanos) / 1e9 + MAX_LEAD_SECONDS) {
            return Results.unavailable("voice_rate: o som chegou rápido demais");
        }
        s.seconds += seconds;
        s.next = seq + 1L;
        join(server, companion, owner, v, s); // quem chegou perto no meio da fala ouve o resto
        s.lastNanos = now;
        s.ended = v.getEnd();
        McVoice.Builder piece = McVoice.newBuilder()
                .setSeq(v.getSeq())
                .setSampleRate(v.getSampleRate())
                .setData(v.getData())
                .setVolume(v.getVolume())
                .setEnd(v.getEnd())
                .setMouth(mouth(v, seconds));
        if (seq == 0L && v.getEmotion().length() <= MAX_EMOTION_CHARS) {
            piece.setEmotion(v.getEmotion());
        }
        send(server, companion, s, piece);
        return reply(s);
    }

    /** A trilha da boca, no máximo do tamanho do som. */
    private static ByteString mouth(CompanionVoiceChunk v, double seconds) {
        int max = (int) Math.ceil(seconds / MOUTH_STEP_SECONDS);
        return v.getMouth().size() <= max ? v.getMouth() : v.getMouth().substring(0, max);
    }

    private static boolean volumeOk(CompanionVoiceChunk v) {
        return v.getVolume() >= 0.0F && v.getVolume() <= 1.0F;
    }

    private static String check(CompanionVoiceChunk v) {
        if (v.getUtterance() == 0L) {
            return "exige utterance > 0";
        }
        if (!volumeOk(v)) {
            return "volume vai de 0 a 1";
        }
        if (!(v.getRangeM() >= 0.0 && v.getRangeM() < Double.POSITIVE_INFINITY)) {
            return "range_m deve ser um número finito >= 0";
        }
        if (v.getData().isEmpty()) {
            return v.getEnd() ? null : "sem data";
        }
        if (v.getData().size() <= HEADER_BYTES || v.getData().size() > MAX_PIECE_BYTES) {
            return "data deve ter de " + (HEADER_BYTES + 1) + " a " + MAX_PIECE_BYTES + " bytes";
        }
        return v.getSampleRate() >= MIN_SAMPLE_RATE && v.getSampleRate() <= MAX_SAMPLE_RATE ? null
                : "sample_rate vai de " + MIN_SAMPLE_RATE + " a " + MAX_SAMPLE_RATE;
    }

    private static boolean busy(UUID companion, UUID owner) {
        int total = 0;
        int mine = 0;
        for (Map.Entry<UUID, Stream> e : STREAMS.entrySet()) {
            if (!e.getKey().equals(companion)) {
                total++;
                if (owner != null && owner.equals(e.getValue().owner)) {
                    mine++;
                }
            }
        }
        return total >= MAX_TOTAL || mine >= MAX_PER_OWNER;
    }

    private static boolean mayStart(UUID payer, long now) {
        long minute = TimeUnit.MINUTES.toNanos(1);
        STARTS.values().removeIf(q -> now - q.peekLast() > minute);
        ArrayDeque<Long> starts = STARTS.computeIfAbsent(payer, k -> new ArrayDeque<>());
        while (!starts.isEmpty() && now - starts.peekFirst() > minute) {
            starts.pollFirst();
        }
        if (starts.size() >= MAX_STARTS_PER_MINUTE) {
            return false;
        }
        starts.addLast(now);
        return true;
    }

    /** Junta à fala quem passou a poder ouvir. O dono não: se começou ouvindo no Studio dele, ouviria duas vezes. */
    private static void join(MinecraftServer server, Entity companion, UUID owner, CompanionVoiceChunk v, Stream s) {
        if (v.getSkipOthers() || v.getSeq() == 0) {
            return;
        }
        for (UUID id : audience(server, companion, owner, s.range, v)) {
            if (!id.equals(owner) && !s.listeners.contains(id)) {
                s.listeners.add(id);
            }
        }
    }

    /** Por que este jogador não ouve, para o log (null = ouve). */
    private static String deafReason(ServerPlayer player, Entity companion, double range, boolean skipped) {
        if (skipped) {
            return "quem fala desligou a voz para os outros (Studio, tela Áudio)";
        }
        if (!RelayServer.playsVoice(player)) {
            return "o jogo dele está sem o ModBridge, numa versão sem voz ou sem saída de som";
        }
        if (player.level() != companion.level()) {
            return "está em outra dimensão";
        }
        double d = Math.sqrt(player.distanceToSqr(companion));
        if (d > range) {
            return "está a " + (int) d + " m (o alcance é " + (int) range + " m)";
        }
        return Tracking.isTrackedBy(companion, player) ? null : "o jogo dele não está mostrando o parceiro";
    }

    /** Quem vai ouvir: tem o mod com voz, enxerga a companheira e está dentro do alcance. */
    private static List<UUID> audience(MinecraftServer server, Entity companion, UUID owner, double range,
            CompanionVoiceChunk v) {
        List<UUID> out = new ArrayList<>();
        for (ServerPlayer player : server.getPlayerList().getPlayers()) {
            boolean isOwner = player.getUUID().equals(owner);
            String deaf = deafReason(player, companion, range, isOwner ? v.getSkipOwner() : v.getSkipOthers());
            if (deaf != null) {
                if (!isOwner) {
                    Log.warnRateLimited("voice-deaf-" + player.getUUID(), 60_000L, "voz: {} não ouve {}: {}",
                            player.getName().getString(), companion.getName().getString(), deaf);
                }
                continue;
            }
            out.add(player.getUUID());
        }
        return out;
    }

    private static void cancel(MinecraftServer server, Entity companion, Stream s) {
        send(server, companion, s, McVoice.newBuilder().setCancel(true));
    }

    private static void send(MinecraftServer server, Entity companion, Stream s, McVoice.Builder piece) {
        if (s.listeners.isEmpty()) {
            return;
        }
        McRelay message = McRelay.newBuilder()
                .setVoice(piece.setStream(s.id).setEntityId(companion.getId()).setRangeM((float) s.range)).build();
        double reach = s.range + LEAVE_MARGIN_M;
        for (UUID id : s.listeners) {
            ServerPlayer player = server.getPlayerList().getPlayer(id);
            if (player == null || !RelayServer.playsVoice(player)) {
                continue;
            }
            // Longe demais: não gasta rede com o som, mas o fim e o corte sempre chegam.
            if (!piece.getData().isEmpty() && !piece.getEnd()
                    && (player.level() != companion.level() || player.distanceToSqr(companion) > reach * reach)) {
                continue;
            }
            RelayServer.send(player, message);
        }
    }

    private static CommandResult reply(Stream s) {
        return Results.ok(CommandReply.newBuilder()
                .setCode(ResultCode.RESULT_CODE_OK)
                .putData("action", ProtoValues.str("voice"))
                .putData("owner", ProtoValues.bool(s != null && s.ownerHears))
                .putData("listeners", ProtoValues.integer(s == null ? 0 : s.listeners.size()))
                .build());
    }
}
