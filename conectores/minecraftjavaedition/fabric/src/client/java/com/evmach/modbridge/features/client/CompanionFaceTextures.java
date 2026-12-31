package com.evmach.modbridge.features.client;

import java.util.Map;

import com.evmach.modbridge.features.companion.CompanionEntity;
import com.evmach.modbridge.features.companion.CompanionFace;
import com.evmach.modbridge.features.companion.CompanionVitals;
import net.minecraft.resources.Identifier;

/**
 * Quadros das camadas emissivas do companheiro (protocolo 1.6): a expressão da viseira e a antena acesa.
 *
 * <p>Texturas 64x64 em {@code assets/modbridge/textures/entity/} ({@code companion_face_<quadro>.png} e
 * {@code companion_antenna_on.png}), transparentes fora da tela do rosto/da ponta da antena, geradas por
 * {@code blockbench/tools/gen_face_textures.py}. O quadro é escolhido pelo tempo de jogo: piscadas
 * (neutral/focused), "…" do pensando, "Z" subindo (resting), boca falando, coração pulsando, lágrima,
 * dor piscando e a barra de "inicializando".
 */
public final class CompanionFaceTextures {
    public static final Identifier ANTENNA_LIT = tex("companion_antenna_on");

    private static final Identifier NEUTRAL = face("neutral");
    private static final Identifier NEUTRAL_BLINK = face("neutral_blink");
    private static final Identifier HAPPY = face("happy");
    private static final Identifier ANGRY = face("angry");
    private static final Identifier SURPRISED = face("surprised");
    private static final Identifier FOCUSED = face("focused");
    private static final Identifier FOCUSED_BLINK = face("focused_blink");
    private static final Identifier[] RESTING = frames("resting", 5);
    private static final Identifier[] THINKING = frames("thinking", 4);
    private static final Identifier[] HURT = frames("hurt", 2);
    private static final Identifier[] SAD = frames("sad", 3);
    private static final Identifier[] LOVE = frames("love", 2);
    private static final Identifier[] TALKING = frames("talking", 3);
    private static final Identifier[] BOOTING = frames("booting", 6);
    /**
     * Falando com a trilha da boca (protocolo 1.11): fechada, meio aberta (larga), aberta e redonda (O/U), com os olhos
     * de cada emoção.
     */
    private static final Identifier[] SPEAKING = {TALKING[0], TALKING[1], TALKING[2], face("talking_3")};
    private static final Map<String, Identifier[]> SPEAKING_EMOTIONS = Map.of(
            "happy", frames("talking_happy", 4),
            "sad", frames("talking_sad", 4),
            "angry", frames("talking_angry", 4),
            "afraid", frames("talking_afraid", 4),
            "surprised", frames("talking_surprised", 4));
    /** Boca falando: fechada, meio aberta, aberta, numa ordem que não parece um metrônomo. */
    private static final int[] TALK_PATTERN = {0, 1, 2, 1, 0, 2, 1, 2, 0, 1};

    /** Período do relógio (múltiplo de 3x90, 3x130, 16 e 6 ticks, os ciclos abaixo, para não "pular"). */
    public static final long CLOCK_PERIOD = 28080L;

    private CompanionFaceTextures() {
    }

    private static Identifier tex(String name) {
        return Identifier.fromNamespaceAndPath("modbridge", "textures/entity/" + name + ".png");
    }

    private static Identifier face(String name) {
        return tex("companion_face_" + name);
    }

    private static Identifier[] frames(String name, int count) {
        Identifier[] out = new Identifier[count];
        for (int i = 0; i < count; i++) {
            out[i] = face(name + "_" + i);
        }
        return out;
    }

    /**
     * Textura do quadro atual da expressão; null = viseira apagada ({@code off}).
     *
     * @param face  expressão efetiva sincronizada ({@link CompanionEntity#getFaceName()})
     * @param since ticks (com fração) desde que a expressão começou
     * @param clock relógio em ticks (com fração), já com o desvio da entidade (piscadas fora de sincronia)
     */
    public static Identifier face(String face, float since, float clock) {
        float t = Math.max(0.0F, since);
        if (face == null) {
            return blink(clock, 90.0F) ? NEUTRAL_BLINK : NEUTRAL;
        }
        return switch (face) {
            case CompanionFace.OFF -> null;
            case CompanionFace.BOOTING -> BOOTING[Math.min(BOOTING.length - 1,
                    (int) (t * BOOTING.length / CompanionVitals.BOOT_TICKS))];
            case CompanionFace.HAPPY -> HAPPY;
            case CompanionFace.ANGRY -> ANGRY;
            case CompanionFace.SURPRISED -> SURPRISED;
            case CompanionFace.FOCUSED -> blink(clock, 130.0F) ? FOCUSED_BLINK : FOCUSED;
            case CompanionFace.RESTING -> RESTING[(int) (t / 7.0F) % RESTING.length];
            case CompanionFace.THINKING -> THINKING[(int) (t / 6.0F) % THINKING.length];
            case CompanionFace.HURT -> HURT[(int) (t / 2.0F) % HURT.length];
            case CompanionFace.SAD -> {
                float m = t % 50.0F;
                yield m < 30.0F ? SAD[0] : m < 38.0F ? SAD[1] : m < 46.0F ? SAD[2] : SAD[0];
            }
            case CompanionFace.LOVE -> LOVE[(int) (t / 6.0F) % LOVE.length];
            case CompanionFace.TALKING -> TALKING[TALK_PATTERN[(int) (t / 3.0F) % TALK_PATTERN.length]];
            default -> blink(clock, 90.0F) ? NEUTRAL_BLINK : NEUTRAL;
        };
    }

    /**
     * Quadro com a boca da trilha da voz (protocolo 1.11); null = a expressão atual não fala (apagada, inicializando, dor
     * e coração, que tomam a tela toda).
     *
     * @param open    abertura 0–15
     * @param shape   0 neutro, 1 A, 2 E, 3 I, 4 O, 5 U
     * @param emotion emoção da fala; vazia = a da expressão atual
     */
    public static Identifier speaking(String face, int open, int shape, String emotion) {
        if (CompanionFace.OFF.equals(face) || CompanionFace.BOOTING.equals(face) || CompanionFace.HURT.equals(face)
                || CompanionFace.LOVE.equals(face)) {
            return null;
        }
        String eyes = emotion == null || emotion.isEmpty() ? face : emotion;
        Identifier[] frames = eyes == null ? SPEAKING : SPEAKING_EMOTIONS.getOrDefault(eyes, SPEAKING);
        if (open < 3) {
            return frames[0];
        }
        return switch (shape) {
            case 4, 5 -> frames[3];
            case 2, 3 -> frames[open < 11 ? 1 : 2];
            default -> frames[open < 8 ? 1 : 2];
        };
    }

    /** Antena acesa (null = apagada): on; blink pisca devagar; inicializando pisca rápido (se não for off). */
    public static Identifier antenna(int mode, int power, float clock) {
        if (power == CompanionEntity.POWER_OFF || mode == CompanionFace.ANTENNA_OFF) {
            return null;
        }
        if (power == CompanionEntity.POWER_BOOTING) {
            return (int) (clock / 3.0F) % 2 == 0 ? ANTENNA_LIT : null;
        }
        if (mode == CompanionFace.ANTENNA_BLINK) {
            return (int) (clock / 8.0F) % 2 == 0 ? ANTENNA_LIT : null;
        }
        return ANTENNA_LIT;
    }

    /** Piscada de 3 ticks a cada {@code period}; a cada 3 ciclos, uma piscada dupla. */
    private static boolean blink(float clock, float period) {
        float c = Math.max(0.0F, clock);
        float m = c % period;
        if (m < 3.0F) {
            return true;
        }
        return ((int) (c / period)) % 3 == 0 && m >= 6.0F && m < 9.0F;
    }
}
