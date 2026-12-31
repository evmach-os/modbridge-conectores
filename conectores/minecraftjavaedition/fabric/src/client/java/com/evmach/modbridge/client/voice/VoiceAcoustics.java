package com.evmach.modbridge.client.voice;

import java.util.Arrays;
import java.util.concurrent.TimeUnit;

import com.evmach.modbridge.client.ClientConfig;
import com.evmach.modbridge.core.Log;

import net.minecraft.client.Minecraft;
import net.minecraft.core.BlockPos;
import net.minecraft.tags.BlockTags;
import net.minecraft.world.level.ClipContext;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.phys.BlockHitResult;
import net.minecraft.world.phys.HitResult;
import net.minecraft.world.phys.Vec3;

import org.lwjgl.openal.AL10;
import org.lwjgl.openal.AL11;
import org.lwjgl.openal.ALC10;
import org.lwjgl.openal.EXTEfx;

/**
 * O lugar na voz das companheiras, com os efeitos do OpenAL (EFX): parede abafa e ambiente fechado dá eco. Poucos raios a
 * cada 100 ms, só enquanto alguém fala. Sem EFX, a parede só abaixa o volume e não há eco. Desligado na config, voz limpa.
 */
final class VoiceAcoustics {
    private static final long SCAN_NANOS = TimeUnit.MILLISECONDS.toNanos(100);
    /** Constante de tempo das transições: sem estalos ao passar por uma quina. */
    private static final float SMOOTH_SECONDS = 0.12F;
    /** Afastamento dos raios laterais: porta ou quina abafa em parte. */
    private static final double SIDE_M = 0.7;
    private static final double ROOM_RAY_M = 40.0;
    private static final double HALL_FROM_M = 5.0;
    private static final int RAYS_PER_SCAN = 3;
    /** Leituras seguidas iguais para o tipo de lugar mudar. */
    private static final int STABLE_SCANS = 3;
    /** Os 5 primeiros apontam para cima (dizem se há teto); os outros, para os lados. */
    private static final Vec3[] ROOM_RAYS = {
        new Vec3(0, 1, 0), new Vec3(0.7, 0.7, 0), new Vec3(-0.7, 0.7, 0), new Vec3(0, 0.7, 0.7), new Vec3(0, 0.7, -0.7),
        new Vec3(1, 0, 0), new Vec3(-1, 0, 0), new Vec3(0, 0, 1), new Vec3(0, 0, -1),
    };
    private static final int UP_RAYS = 5;
    /** Sem EFX: o volume que sobra atrás de uma parede. */
    private static final float WALL_GAIN = 0.45F;

    /** Tipo de lugar: volume do eco, duração (s) e quanto os agudos duram. */
    private enum Place {
        OPEN(0.0F, 0.5F, 0.5F),
        ROOM(0.2F, 0.5F, 0.5F),
        CAVE(0.45F, 1.8F, 0.7F),
        HALL(0.8F, 1.3F, 0.8F);

        final float gain;
        final float decay;
        final float highs;

        Place(float gain, float decay, float highs) {
            this.gain = gain;
            this.decay = decay;
            this.highs = highs;
        }
    }

    /** O que uma fonte tem aplicado. */
    static final class State {
        private boolean scanned;
        private long lastScan;
        private long lastUpdate;
        private float target;
        private float occlusion;
        private float appliedOcclusion = -1.0F;
        private float appliedHighs = -1.0F;
        private boolean attached;
    }

    private static boolean prepared;
    private static boolean supported;
    /** Nem os raios funcionam: voz limpa. */
    private static boolean broken;
    private static int filter;
    private static int slot;
    private static int effect;

    private static final double[] DISTANCES = new double[ROOM_RAYS.length];
    private static final boolean[] ROUGH = new boolean[ROOM_RAYS.length];
    private static int nextRay;
    private static long lastRoomScan = longAgo();
    private static long lastRoomUpdate;
    private static Place place = Place.OPEN;
    private static Place candidate = Place.OPEN;
    private static int candidateScans;
    private static float slotGain;

    private VoiceAcoustics() {
    }

    /** Uma vez por quadro, com alguma fala aberta: o eco do lugar onde está quem ouve. */
    static void updateRoom(Minecraft minecraft) {
        if (!active(minecraft) || !supported || slot == 0) {
            return;
        }
        long now = System.nanoTime();
        if (now - lastRoomScan >= SCAN_NANOS) {
            boolean stale = now - lastRoomScan > SCAN_NANOS * 20L;
            lastRoomScan = now;
            scanRoom(minecraft, stale);
        }
        float gain = approach(slotGain, place.gain, now - lastRoomUpdate);
        lastRoomUpdate = now;
        if (gain != slotGain) {
            slotGain = gain;
            EXTEfx.alAuxiliaryEffectSlotf(slot, EXTEfx.AL_EFFECTSLOT_GAIN, gain);
        }
    }

    /** Aplica parede e distância a uma fonte. Devolve o ganho a pôr no volume: 1, ou o da parede quando não há EFX. */
    static float update(Minecraft minecraft, int source, State state, Vec3 mouth, float fullVolume, float range) {
        if (!active(minecraft)) {
            detach(source, state);
            return 1.0F;
        }
        Vec3 ear = minecraft.gameRenderer.mainCamera().position();
        long now = System.nanoTime();
        if (now - state.lastScan >= SCAN_NANOS || !state.scanned) {
            state.scanned = true;
            state.lastScan = now;
            state.target = occlusion(minecraft, ear, mouth);
        }
        if (!supported) {
            detach(source, state);
            return lerp(state.target, 1.0F, WALL_GAIN); // quem chama põe a rampa
        }
        // A fala começa já abafada; depois muda aos poucos.
        state.occlusion = state.attached ? approach(state.occlusion, state.target, now - state.lastUpdate) : state.target;
        state.lastUpdate = now;
        float far = (float) Math.clamp((ear.distanceTo(mouth) - fullVolume) / Math.max(1.0F, range - fullVolume), 0.0, 1.0);
        float highs = 1.0F - 0.4F * far;
        if (state.attached && Math.abs(state.occlusion - state.appliedOcclusion) < 0.005F
                && Math.abs(highs - state.appliedHighs) < 0.01F) {
            return 1.0F;
        }
        AL10.alGetError();
        // O OpenAL copia o filtro ao ligar na fonte: um só serve para todas.
        if (slot != 0) {
            setFilter(lerp(state.occlusion, 1.0F, 0.7F), lerp(state.occlusion, highs, 0.4F * highs));
            AL10.alSourcef(source, EXTEfx.AL_ROOM_ROLLOFF_FACTOR, 1.0F); // o eco também some com a distância
            AL11.alSource3i(source, EXTEfx.AL_AUXILIARY_SEND_FILTER, slot, 0, filter);
        }
        setFilter(lerp(state.occlusion, 1.0F, 0.5F), lerp(state.occlusion, highs, 0.08F * highs));
        AL10.alSourcei(source, EXTEfx.AL_DIRECT_FILTER, filter);
        state.attached = true;
        state.appliedOcclusion = state.occlusion;
        state.appliedHighs = highs;
        if (AL10.alGetError() != AL10.AL_NO_ERROR) {
            Log.warn("voz: efeitos de som recusados pela placa; a parede passa a só abaixar o volume");
            supported = false;
            detach(source, state);
            return lerp(state.target, 1.0F, WALL_GAIN);
        }
        return 1.0F;
    }

    /** Antes de o contexto fechar, com as fontes já soltas. */
    static void close() {
        if (prepared) {
            deleteObjects();
        }
        forget();
    }

    /** O contexto anterior morreu, com tudo dele. */
    static void forget() {
        prepared = false;
        supported = false;
        broken = false;
        filter = 0;
        slot = 0;
        effect = 0;
        slotGain = 0.0F;
        place = Place.OPEN;
        candidate = Place.OPEN;
        lastRoomScan = longAgo();
    }

    /** Falhou: fica só o volume da parede; se falhar de novo, a voz segue limpa até o som reabrir. */
    static void disable(Throwable e) {
        broken = !supported;
        supported = false;
        Log.warn("voz: efeitos de som desligados por um erro: {}", e.toString());
    }

    private static long longAgo() {
        return System.nanoTime() - TimeUnit.HOURS.toNanos(1);
    }

    /** A chave está ligada (com ou sem EFX). */
    private static boolean active(Minecraft minecraft) {
        if (broken || minecraft.level == null || !ClientConfig.voiceEffects(minecraft)) {
            return false;
        }
        if (!prepared) {
            prepared = true;
            try {
                supported = prepare();
            } catch (RuntimeException | LinkageError e) {
                Log.warn("voz: não deu para criar os efeitos de som: {}", e.toString());
            }
        }
        return true;
    }

    private static boolean prepare() {
        long device = ALC10.alcGetContextsDevice(ALC10.alcGetCurrentContext());
        if (device == 0L || !ALC10.alcIsExtensionPresent(device, "ALC_EXT_EFX")) {
            Log.info("voz: este OpenAL não tem efeitos (EFX); a parede só abaixa o volume, sem eco");
            return false;
        }
        AL10.alGetError();
        filter = EXTEfx.alGenFilters();
        EXTEfx.alFilteri(filter, EXTEfx.AL_FILTER_TYPE, EXTEfx.AL_FILTER_LOWPASS);
        if (AL10.alGetError() != AL10.AL_NO_ERROR) {
            deleteObjects();
            return false;
        }
        if (ALC10.alcGetInteger(device, EXTEfx.ALC_MAX_AUXILIARY_SENDS) > 0) {
            slot = EXTEfx.alGenAuxiliaryEffectSlots();
            effect = EXTEfx.alGenEffects();
            EXTEfx.alEffecti(effect, EXTEfx.AL_EFFECT_TYPE, EXTEfx.AL_EFFECT_REVERB);
            EXTEfx.alAuxiliaryEffectSlotf(slot, EXTEfx.AL_EFFECTSLOT_GAIN, 0.0F);
            if (AL10.alGetError() != AL10.AL_NO_ERROR) {
                deleteReverb(); // só o eco fica de fora
            }
        }
        return true;
    }

    private static void deleteObjects() {
        deleteReverb();
        if (filter != 0) {
            EXTEfx.alDeleteFilters(filter);
            filter = 0;
        }
        AL10.alGetError();
    }

    private static void deleteReverb() {
        if (slot != 0) {
            EXTEfx.alDeleteAuxiliaryEffectSlots(slot);
            slot = 0;
        }
        if (effect != 0) {
            EXTEfx.alDeleteEffects(effect);
            effect = 0;
        }
        AL10.alGetError();
    }

    private static void detach(int source, State state) {
        if (!state.attached) {
            return;
        }
        state.attached = false;
        AL10.alSourcei(source, EXTEfx.AL_DIRECT_FILTER, EXTEfx.AL_FILTER_NULL);
        if (slot != 0) {
            AL11.alSource3i(source, EXTEfx.AL_AUXILIARY_SEND_FILTER, EXTEfx.AL_EFFECTSLOT_NULL, 0,
                    EXTEfx.AL_FILTER_NULL);
        }
        AL10.alGetError();
    }

    private static void setFilter(float gain, float highs) {
        EXTEfx.alFilterf(filter, EXTEfx.AL_LOWPASS_GAIN, gain);
        EXTEfx.alFilterf(filter, EXTEfx.AL_LOWPASS_GAINHF, highs);
    }

    // ---------------------------------------------------------------- raios

    /** 0 = caminho livre, 1 = parede: três raios do ouvido à boca e aos dois lados dela. */
    private static float occlusion(Minecraft minecraft, Vec3 ear, Vec3 mouth) {
        float center = blocked(minecraft, ear, mouth);
        double dx = mouth.x - ear.x;
        double dz = mouth.z - ear.z;
        double flat = Math.sqrt(dx * dx + dz * dz);
        if (flat < 0.5) {
            return center;
        }
        Vec3 side = new Vec3(-dz / flat * SIDE_M, 0.0, dx / flat * SIDE_M);
        return (center + side(minecraft, ear, mouth.add(side), center) + side(minecraft, ear, mouth.subtract(side), center)) / 3.0F;
    }

    /** O lado que cai dentro de um bloco (ela encostada na parede) não diz nada: vale o do meio. */
    private static float side(Minecraft minecraft, Vec3 ear, Vec3 to, float center) {
        BlockPos pos = BlockPos.containing(to);
        return minecraft.level.getBlockState(pos).getCollisionShape(minecraft.level, pos).isEmpty()
                ? blocked(minecraft, ear, to) : center;
    }

    private static float blocked(Minecraft minecraft, Vec3 from, Vec3 to) {
        BlockHitResult hit = clip(minecraft, from, to);
        if (hit.getType() == HitResult.Type.MISS) {
            return 0.0F;
        }
        return minecraft.level.getBlockState(hit.getBlockPos()).is(BlockTags.LEAVES) ? 0.4F : 1.0F;
    }

    private static BlockHitResult clip(Minecraft minecraft, Vec3 from, Vec3 to) {
        return minecraft.level.clip(new ClipContext(from, to, ClipContext.Block.COLLIDER, ClipContext.Fluid.NONE,
                minecraft.player));
    }

    private static void scanRoom(Minecraft minecraft, boolean all) {
        Vec3 ear = minecraft.gameRenderer.mainCamera().position();
        for (int i = all ? ROOM_RAYS.length : RAYS_PER_SCAN; i > 0; i--) {
            BlockHitResult hit = clip(minecraft, ear, ear.add(ROOM_RAYS[nextRay].scale(ROOM_RAY_M)));
            BlockState block = hit.getType() == HitResult.Type.MISS ? null
                    : minecraft.level.getBlockState(hit.getBlockPos());
            boolean open = block == null || block.is(BlockTags.LEAVES); // copa de árvore não é teto
            DISTANCES[nextRay] = open ? ROOM_RAY_M : hit.getLocation().distanceTo(ear);
            ROUGH[nextRay] = !open && (block.is(BlockTags.BASE_STONE_OVERWORLD) || block.is(BlockTags.BASE_STONE_NETHER));
            nextRay = (nextRay + 1) % ROOM_RAYS.length;
        }
        Place seen = classify();
        candidateScans = seen == candidate ? candidateScans + 1 : 1;
        candidate = seen;
        if (seen != place && (all || candidateScans >= STABLE_SCANS)) {
            place = seen;
            if (seen != Place.OPEN) {
                EXTEfx.alEffectf(effect, EXTEfx.AL_REVERB_DECAY_TIME, seen.decay);
                EXTEfx.alEffectf(effect, EXTEfx.AL_REVERB_DECAY_HFRATIO, seen.highs);
                EXTEfx.alAuxiliaryEffectSloti(slot, EXTEfx.AL_EFFECTSLOT_EFFECT, effect);
                AL10.alGetError();
            }
        }
    }

    private static Place classify() {
        int openAbove = 0;
        int rough = 0;
        for (int i = 0; i < ROOM_RAYS.length; i++) {
            if (i < UP_RAYS && DISTANCES[i] >= ROOM_RAY_M) {
                openAbove++;
            }
            if (ROUGH[i]) {
                rough++;
            }
        }
        if (openAbove >= 2) {
            return Place.OPEN;
        }
        if (rough * 2 > ROOM_RAYS.length) {
            return Place.CAVE;
        }
        return Arrays.stream(DISTANCES).average().orElse(0.0) >= HALL_FROM_M ? Place.HALL : Place.ROOM;
    }

    // ---------------------------------------------------------------- contas

    private static float approach(float from, float to, long nanos) {
        if (Math.abs(to - from) < 0.002F) {
            return to;
        }
        return from + (to - from) * (1.0F - (float) Math.exp(-Math.max(0L, nanos) / 1e9 / SMOOTH_SECONDS));
    }

    private static float lerp(float t, float a, float b) {
        return a + (b - a) * t;
    }
}
