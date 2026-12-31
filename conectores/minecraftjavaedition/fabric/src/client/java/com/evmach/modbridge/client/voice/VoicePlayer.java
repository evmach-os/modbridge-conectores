package com.evmach.modbridge.client.voice;

import java.nio.ShortBuffer;
import java.util.ArrayDeque;
import java.util.HashMap;
import java.util.Iterator;
import java.util.Map;
import java.util.concurrent.TimeUnit;

import com.evmach.modbridge.core.Log;
import com.evmach.modbridge.protocol.v1.McRelay;
import com.evmach.modbridge.protocol.v1.McVoice;
import com.google.protobuf.InvalidProtocolBufferException;

import net.minecraft.client.Minecraft;
import net.minecraft.sounds.SoundSource;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.phys.Vec3;

import org.lwjgl.openal.AL10;
import org.lwjgl.openal.AL11;
import org.lwjgl.openal.ALC10;
import org.lwjgl.openal.EXTSourceDistanceModel;
import org.lwjgl.system.MemoryUtil;

/**
 * Toca a voz das companheiras no OpenAL do próprio jogo (protocolo 1.10, CONTRACTS.md §25): uma fonte mono por fala, na
 * posição da entidade, acompanhando-a. O volume é o da categoria "Voz/Fala" das opções de som (0 = mudo). Os pedaços vão
 * para a fila do OpenAL assim que chegam: um quadro lento não corta o som.
 *
 * <p>Protocolo 1.11: a trilha da boca anda com o som que toca ({@link #mouth}), o volume muda na hora ({@code set_volume})
 * e o lugar abafa ou dá eco ({@link VoiceAcoustics}).
 */
public final class VoicePlayer {
    /** Som guardado antes de começar (e de voltar, se faltar): esconde a variação da rede. */
    private static final double START_SECONDS = 0.2;
    private static final double MAX_QUEUED_SECONDS = 10.0;
    private static final int MAX_VOICES = 8;
    private static final int MAX_PIECE_BYTES = 12_004;
    private static final float FULL_VOLUME_M = 2.0F;
    private static final long STALE_NANOS = TimeUnit.SECONDS.toNanos(5);
    /** Bem mais que a fala mais longa. */
    private static final long MOUTH_ENDED_KEEP_NANOS = TimeUnit.MINUTES.toNanos(3);
    private static final long GONE_NANOS = TimeUnit.SECONDS.toNanos(1);
    /** Primeiro byte de um McRelay com {@code voice} (campo 9, com tamanho). */
    private static final byte VOICE_TAG = (byte) (McRelay.VOICE_FIELD_NUMBER << 3 | 2);

    /** Cada byte da trilha da boca vale 40 ms de som. */
    private static final double MOUTH_STEP_SECONDS = 0.04;
    /** Mudança de volume de ponta a ponta: curta, mas sem estalo. */
    private static final double VOLUME_RAMP_NANOS = 50e6;

    /** A boca agora: abertura 0–15, formato (0 neutro, 1 A, 2 E, 3 I, 4 O, 5 U) e a emoção da fala ("" = neutra). */
    public record Mouth(int open, int shape, String emotion) {
    }

    /** Um pedaço na fila do OpenAL e a trilha da boca dele. */
    private record Piece(double seconds, byte[] mouth) {
    }

    private static final class Voice {
        int source;
        float range;
        int entityId;
        long next;
        /** Volume pedido e o que está valendo (chega nele em rampa). */
        float volume;
        float gain;
        /** Quanto a parede deixa passar quando não há EFX (senão, 1). */
        float wall = 1.0F;
        long lastGainNanos;
        String emotion = "";
        boolean hasMouth;
        /** Byte da trilha no ponto que está tocando. */
        int mouth;
        boolean ended;
        double queuedSeconds;
        long lastPieceNanos;
        long lastSeenNanos;
        final ArrayDeque<Piece> pieces = new ArrayDeque<>();
        final VoiceAcoustics.State acoustics = new VoiceAcoustics.State();
    }

    private static final Map<Long, Voice> VOICES = new HashMap<>();
    /** Entidade -> quando a última fala com trilha da boca acabou. */
    private static final Map<Integer, Long> MOUTH_ENDED = new HashMap<>();
    private static long context;
    private static boolean broken;

    private VoicePlayer() {
    }

    /** O jogo tem uma saída de som aberta. */
    public static synchronized boolean ready() {
        try {
            return !broken && ALC10.alcGetCurrentContext() != 0L;
        } catch (RuntimeException | LinkageError e) {
            return false;
        }
    }

    /** A boca da fala que esta entidade está dizendo; null = sem fala ou sem trilha (host antigo). */
    public static synchronized Mouth mouth(int entityId) {
        long newest = -1L;
        Voice voice = null;
        for (Map.Entry<Long, Voice> e : VOICES.entrySet()) {
            if (e.getValue().entityId == entityId && e.getKey() > newest) {
                newest = e.getKey();
                voice = e.getValue();
            }
        }
        return voice == null || !voice.hasMouth ? null
                : new Mouth(voice.mouth & 0x0F, voice.mouth >> 4 & 0x0F, voice.emotion);
    }

    /** Uma fala com trilha acabou (ou foi cortada) nos últimos {@code ticks}: a boca fica fechada. */
    public static synchronized boolean mouthEndedWithin(int entityId, float ticks) {
        Long at = MOUTH_ENDED.get(entityId);
        return at != null && System.nanoTime() - at <= (long) (ticks * 50e6);
    }

    /** true se o payload é um pedaço de voz (já tratado). Na thread do cliente. */
    public static boolean accept(Minecraft minecraft, byte[] data) {
        if (data == null || data.length == 0 || data[0] != VOICE_TAG) {
            return false;
        }
        try {
            onPiece(minecraft, McRelay.parseFrom(data).getVoice());
        } catch (InvalidProtocolBufferException e) {
            Log.warnRateLimited("voice-parse", 10_000L, "voz: pedaço inválido do servidor: {}", e.getMessage());
        } catch (RuntimeException | LinkageError e) {
            fail(e);
        }
        return true;
    }

    private static synchronized void onPiece(Minecraft minecraft, McVoice v) {
        if (!ready() || minecraft.level == null) {
            return;
        }
        forgetOldContext();
        Voice voice = VOICES.get(v.getStream());
        if (v.getCancel()) {
            if (voice != null) {
                release(voice);
                VOICES.remove(v.getStream());
            }
            return;
        }
        if (v.getSetVolume()) {
            // Só o volume, também do que já está na fila; não conta na sequência.
            if (voice != null) {
                voice.volume = Math.clamp(v.getVolume(), 0.0F, 1.0F);
            }
            return;
        }
        byte[] data = v.getData().toByteArray();
        boolean sound = data.length > ImaAdpcm.HEADER_BYTES && data.length <= MAX_PIECE_BYTES
                && v.getSampleRate() >= 8_000 && v.getSampleRate() <= 48_000;
        if (voice == null) {
            if (!sound || VOICES.size() >= MAX_VOICES || (voice = open(v)) == null) {
                return;
            }
            VOICES.put(v.getStream(), voice);
        }
        long seq = Integer.toUnsignedLong(v.getSeq());
        if (seq < voice.next) {
            return;
        }
        voice.next = seq + 1L;
        voice.volume = Math.clamp(v.getVolume(), 0.0F, 1.0F);
        voice.ended = v.getEnd();
        voice.lastPieceNanos = System.nanoTime();
        if (sound) {
            drain(voice);
            queue(voice, data, v.getSampleRate(), v.getMouth().toByteArray());
        }
        update(minecraft, voice, 1.0F);
    }

    /** A cada quadro: posição, volume e começo/fim de cada fala. */
    public static synchronized void onFrame(Minecraft minecraft) {
        if (VOICES.isEmpty()) {
            return;
        }
        try {
            forgetOldContext();
            if (minecraft.level != null) {
                try {
                    VoiceAcoustics.updateRoom(minecraft);
                } catch (RuntimeException | LinkageError e) {
                    VoiceAcoustics.disable(e);
                }
            }
            float partial = minecraft.getDeltaTracker().getGameTimeDeltaPartialTick(true);
            Iterator<Voice> it = VOICES.values().iterator();
            while (it.hasNext()) {
                Voice voice = it.next();
                if (minecraft.level == null || !update(minecraft, voice, partial)) {
                    release(voice);
                    it.remove();
                }
            }
        } catch (RuntimeException | LinkageError e) {
            fail(e);
        }
    }

    /** O jogo vai fechar a saída de som (trocou de dispositivo, recarregou os recursos ou está saindo). */
    public static synchronized void onSoundClosing() {
        try {
            VOICES.values().forEach(VoicePlayer::release);
            VoiceAcoustics.close();
        } catch (RuntimeException | LinkageError e) {
            Log.debug("voz: {}", e.toString());
        }
        VOICES.clear();
    }

    private static void forgetOldContext() {
        long now = ALC10.alcGetCurrentContext();
        if (now != context) {
            VOICES.values().forEach(VoicePlayer::closeMouth);
            VOICES.clear(); // as fontes morreram com o contexto anterior
            VoiceAcoustics.forget();
            context = now;
        }
    }

    private static Voice open(McVoice v) {
        AL10.alGetError();
        int source = AL10.alGenSources();
        if (AL10.alGetError() != AL10.AL_NO_ERROR || !AL10.alIsSource(source)) {
            Log.warnRateLimited("voice-source", 10_000L, "voz: o jogo está sem fontes de som livres");
            return null;
        }
        float range = Math.clamp(v.getRangeM(), 4.0F, 64.0F);
        AL10.alSourcei(source, AL10.AL_SOURCE_RELATIVE, AL10.AL_FALSE);
        AL10.alSourcei(source, AL10.AL_DISTANCE_MODEL, AL11.AL_LINEAR_DISTANCE_CLAMPED);
        AL10.alSourcef(source, AL10.AL_MAX_DISTANCE, range);
        AL10.alSourcef(source, AL10.AL_REFERENCE_DISTANCE, FULL_VOLUME_M);
        AL10.alSourcef(source, AL10.AL_ROLLOFF_FACTOR, 1.0F);
        AL10.alSourcef(source, AL10.AL_GAIN, 0.0F);
        Voice voice = new Voice();
        voice.source = source;
        voice.entityId = v.getEntityId();
        voice.lastSeenNanos = System.nanoTime();
        voice.lastGainNanos = voice.lastSeenNanos;
        voice.gain = Math.clamp(v.getVolume(), 0.0F, 1.0F);
        voice.emotion = v.getEmotion();
        voice.range = range;
        return voice;
    }

    private static void queue(Voice voice, byte[] data, int rate, byte[] mouth) {
        int samples = ImaAdpcm.samples(data);
        double seconds = (double) samples / rate;
        if (voice.queuedSeconds + seconds > MAX_QUEUED_SECONDS) {
            return;
        }
        ShortBuffer pcm = MemoryUtil.memAllocShort(samples);
        try {
            ImaAdpcm.decode(data, pcm);
            pcm.flip();
            int buffer = AL10.alGenBuffers();
            AL10.alBufferData(buffer, AL10.AL_FORMAT_MONO16, pcm, rate);
            AL10.alSourceQueueBuffers(voice.source, buffer);
        } finally {
            MemoryUtil.memFree(pcm);
        }
        voice.pieces.addLast(new Piece(seconds, mouth));
        voice.hasMouth |= mouth.length > 0;
        voice.queuedSeconds += seconds;
    }

    /** Recolhe o que já tocou. Parada por falta de som, a fonte volta ao início para aceitar mais. */
    private static void drain(Voice voice) {
        boolean stopped = AL10.alGetSourcei(voice.source, AL10.AL_SOURCE_STATE) == AL10.AL_STOPPED;
        for (int done = AL10.alGetSourcei(voice.source, AL10.AL_BUFFERS_PROCESSED); done > 0; done--) {
            AL10.alDeleteBuffers(AL10.alSourceUnqueueBuffers(voice.source));
            Piece piece = voice.pieces.pollFirst();
            voice.queuedSeconds = piece == null || voice.pieces.isEmpty() ? 0.0 : voice.queuedSeconds - piece.seconds();
        }
        if (stopped) {
            AL10.alSourceRewind(voice.source);
        }
    }

    /** false = a fala acabou. */
    private static boolean update(Minecraft minecraft, Voice voice, float partial) {
        long now = System.nanoTime();
        Entity entity = minecraft.level.getEntity(voice.entityId);
        if (entity != null) {
            Vec3 at = entity.getEyePosition(partial);
            AL10.alSource3f(voice.source, AL10.AL_POSITION, (float) at.x, (float) at.y, (float) at.z);
            voice.lastSeenNanos = now;
            try {
                voice.wall = VoiceAcoustics.update(minecraft, voice.source, voice.acoustics, at, FULL_VOLUME_M, voice.range);
            } catch (RuntimeException | LinkageError e) {
                voice.wall = 1.0F;
                VoiceAcoustics.disable(e);
            }
        } else if (now - voice.lastSeenNanos > GONE_NANOS) {
            return false;
        }
        float step = (float) ((now - voice.lastGainNanos) / VOLUME_RAMP_NANOS);
        voice.lastGainNanos = now;
        voice.gain += Math.clamp(voice.volume * voice.wall - voice.gain, -step, step);
        AL10.alSourcef(voice.source, AL10.AL_GAIN,
                entity == null ? 0.0F : voice.gain * minecraft.options.getFinalSoundSourceVolume(SoundSource.VOICE));

        int state = AL10.alGetSourcei(voice.source, AL10.AL_SOURCE_STATE);
        if (minecraft.isPaused()) {
            if (state == AL10.AL_PLAYING) {
                AL10.alSourcePause(voice.source);
            }
            voice.lastPieceNanos = now;
            return true;
        }
        drain(voice);
        voice.mouth = state == AL10.AL_PLAYING ? mouthNow(voice) : 0;
        if (state == AL10.AL_PLAYING) {
            return true;
        }
        if (voice.pieces.isEmpty()) {
            return !voice.ended && now - voice.lastPieceNanos < STALE_NANOS;
        }
        if (state == AL10.AL_PAUSED || voice.ended || voice.queuedSeconds >= START_SECONDS
                || now - voice.lastPieceNanos > STALE_NANOS) {
            AL10.alSourcePlay(voice.source);
        }
        return true;
    }

    /** O byte da trilha no ponto que está tocando (o tempo do OpenAL conta do primeiro pedaço ainda na fila). */
    private static int mouthNow(Voice voice) {
        if (!voice.hasMouth) {
            return 0;
        }
        double at = AL10.alGetSourcef(voice.source, AL11.AL_SEC_OFFSET);
        for (Piece piece : voice.pieces) {
            if (at < piece.seconds()) {
                int i = (int) (at / MOUTH_STEP_SECONDS);
                return i < piece.mouth().length ? piece.mouth()[i] & 0xFF : 0;
            }
            at -= piece.seconds();
        }
        return 0;
    }

    private static void closeMouth(Voice voice) {
        if (voice.hasMouth) {
            long now = System.nanoTime();
            MOUTH_ENDED.values().removeIf(at -> now - at > MOUTH_ENDED_KEEP_NANOS);
            MOUTH_ENDED.put(voice.entityId, now);
        }
    }

    private static void release(Voice voice) {
        closeMouth(voice);
        AL10.alSourceStop(voice.source);
        for (int left = AL10.alGetSourcei(voice.source, AL10.AL_BUFFERS_QUEUED); left > 0; left--) {
            AL10.alDeleteBuffers(AL10.alSourceUnqueueBuffers(voice.source));
        }
        AL10.alDeleteSources(voice.source);
    }

    /** Sem voz pelo jogo até reabrir: o servidor é avisado e a fala volta a sair pelo ModBridge. */
    private static synchronized void fail(Throwable e) {
        broken = true;
        VOICES.values().forEach(VoicePlayer::closeMouth);
        VOICES.clear();
        Log.warn("voz: desativada neste jogo por um erro: {}", e.toString());
    }
}
