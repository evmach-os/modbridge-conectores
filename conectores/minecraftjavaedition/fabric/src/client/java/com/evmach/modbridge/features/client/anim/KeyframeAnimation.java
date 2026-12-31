package com.evmach.modbridge.features.client.anim;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.Comparator;
import java.util.List;
import java.util.function.Function;
import net.minecraft.client.model.geom.ModelPart;

/**
 * Animação por keyframes do sistema próprio do mod (sem GeckoLib e sem a classe vanilla de
 * mesmo nome): canais de rotação/posição/escala por osso, keyframes com tempo em segundos e
 * interpolação linear, Catmull-Rom ou degrau, modo de loop e duração.
 *
 * <p>Os valores ficam na convenção do Blockbench (como aparecem no painel de keyframes e no
 * .bbmodel): rotação em graus, posição em pixels, escala como multiplicador. A conversão para o
 * espaço do {@link ModelPart} (eixos X e Y invertidos no formato "Modded Entity") é feita aqui:
 * rotação {@code (-x, -y, z)}, posição {@code (-x, -y, z)}.
 */
public final class KeyframeAnimation {
    public enum Channel { ROTATION, POSITION, SCALE }

    public enum Interpolation { LINEAR, CATMULLROM, STEP }

    /** ONCE toca uma vez e some; LOOP repete; HOLD para na pose final. */
    public enum LoopMode { ONCE, LOOP, HOLD }

    public record Keyframe(float time, float x, float y, float z, Interpolation interpolation) {
    }

    public record Track(String bone, Channel channel, Keyframe[] keyframes) {
    }

    private static final float DEG_TO_RAD = (float) (Math.PI / 180.0);

    private final String name;
    private final float length;
    private final LoopMode loopMode;
    private final boolean override;
    private final List<Track> tracks;

    private KeyframeAnimation(String name, float length, LoopMode loopMode, boolean override, List<Track> tracks) {
        this.name = name;
        this.length = length;
        this.loopMode = loopMode;
        this.override = override;
        this.tracks = tracks;
    }

    public static Keyframe kf(float time, float x, float y, float z, Interpolation interpolation) {
        return new Keyframe(time, x, y, z, interpolation);
    }

    public static Builder builder(String name, float length, LoopMode loopMode, boolean override) {
        return new Builder(name, length, loopMode, override);
    }

    public String name() {
        return this.name;
    }

    /** Duração em segundos. */
    public float length() {
        return this.length;
    }

    public LoopMode loopMode() {
        return this.loopMode;
    }

    /** true = substitui a base procedural (idle/walk) em vez de somar. */
    public boolean override() {
        return this.override;
    }

    public List<Track> tracks() {
        return this.tracks;
    }

    /**
     * Tempo local (s) para um tempo decorrido, no modo pedido; -1 se a animação já terminou (ONCE).
     */
    public float localTime(float elapsed, LoopMode mode) {
        if (elapsed < 0.0F) {
            return 0.0F;
        }
        if (this.length <= 0.0F) {
            return mode == LoopMode.ONCE && elapsed > 0.0F ? -1.0F : 0.0F;
        }
        return switch (mode) {
            case LOOP -> elapsed % this.length;
            case HOLD -> Math.min(elapsed, this.length);
            case ONCE -> elapsed > this.length ? -1.0F : elapsed;
        };
    }

    /**
     * Soma a animação (com peso 0..1) à pose atual das partes. {@code parts} acha uma parte pelo
     * nome do osso (null = osso inexistente, ignorado).
     */
    public void apply(Function<String, ModelPart> parts, float time, float weight) {
        if (weight <= 0.0F) {
            return;
        }
        float[] v = new float[3];
        for (Track track : this.tracks) {
            ModelPart part = parts.apply(track.bone());
            if (part == null) {
                continue;
            }
            sample(track.keyframes(), time, v);
            switch (track.channel()) {
                case ROTATION -> {
                    part.xRot += -v[0] * DEG_TO_RAD * weight;
                    part.yRot += -v[1] * DEG_TO_RAD * weight;
                    part.zRot += v[2] * DEG_TO_RAD * weight;
                }
                case POSITION -> {
                    part.x += -v[0] * weight;
                    part.y += -v[1] * weight;
                    part.z += v[2] * weight;
                }
                case SCALE -> {
                    part.xScale += (v[0] - 1.0F) * weight;
                    part.yScale += (v[1] - 1.0F) * weight;
                    part.zScale += (v[2] - 1.0F) * weight;
                }
            }
        }
    }

    /** Valor interpolado de um canal no tempo t (s). */
    static void sample(Keyframe[] kfs, float t, float[] out) {
        int n = kfs.length;
        if (n == 0) {
            out[0] = 0.0F;
            out[1] = 0.0F;
            out[2] = 0.0F;
            return;
        }
        if (n == 1 || t <= kfs[0].time()) {
            set(out, kfs[0]);
            return;
        }
        if (t >= kfs[n - 1].time()) {
            set(out, kfs[n - 1]);
            return;
        }
        int i = 0;
        while (i < n - 2 && t >= kfs[i + 1].time()) {
            i++;
        }
        Keyframe a = kfs[i];
        Keyframe b = kfs[i + 1];
        float span = b.time() - a.time();
        float alpha = span > 0.0F ? (t - a.time()) / span : 1.0F;
        if (a.interpolation() == Interpolation.STEP) {
            set(out, a);
            return;
        }
        if (a.interpolation() == Interpolation.CATMULLROM || b.interpolation() == Interpolation.CATMULLROM) {
            Keyframe p0 = kfs[Math.max(0, i - 1)];
            Keyframe p3 = kfs[Math.min(n - 1, i + 2)];
            out[0] = catmullRom(p0.x(), a.x(), b.x(), p3.x(), alpha);
            out[1] = catmullRom(p0.y(), a.y(), b.y(), p3.y(), alpha);
            out[2] = catmullRom(p0.z(), a.z(), b.z(), p3.z(), alpha);
            return;
        }
        out[0] = a.x() + (b.x() - a.x()) * alpha;
        out[1] = a.y() + (b.y() - a.y()) * alpha;
        out[2] = a.z() + (b.z() - a.z()) * alpha;
    }

    private static void set(float[] out, Keyframe k) {
        out[0] = k.x();
        out[1] = k.y();
        out[2] = k.z();
    }

    static float catmullRom(float p0, float p1, float p2, float p3, float t) {
        float t2 = t * t;
        float t3 = t2 * t;
        return 0.5F * ((2.0F * p1)
                + (-p0 + p2) * t
                + (2.0F * p0 - 5.0F * p1 + 4.0F * p2 - p3) * t2
                + (-p0 + 3.0F * p1 - 3.0F * p2 + p3) * t3);
    }

    /** Construtor fluente usado por {@link CompanionAnimations} (gerado a partir do .bbmodel). */
    public static final class Builder {
        private final String name;
        private final float length;
        private final LoopMode loopMode;
        private final boolean override;
        private final List<Track> tracks = new ArrayList<>();

        private Builder(String name, float length, LoopMode loopMode, boolean override) {
            this.name = name;
            this.length = length;
            this.loopMode = loopMode;
            this.override = override;
        }

        public Builder add(String bone, Channel channel, Keyframe... keyframes) {
            Keyframe[] sorted = Arrays.copyOf(keyframes, keyframes.length);
            Arrays.sort(sorted, Comparator.comparingDouble(Keyframe::time));
            this.tracks.add(new Track(bone, channel, sorted));
            return this;
        }

        public KeyframeAnimation build() {
            return new KeyframeAnimation(this.name, this.length, this.loopMode, this.override,
                    Collections.unmodifiableList(new ArrayList<>(this.tracks)));
        }
    }
}
