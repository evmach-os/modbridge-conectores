package com.evmach.modbridge.client;

/**
 * Matemática da "mira suave" do look, sem dependência do Minecraft (testável à parte): duração do
 * giro pelo ângulo, curva com aceleração e freio e o caminho mais curto do yaw. Ângulos em graus.
 */
public final class AimMath {
    /** Duração do giro automático para um ângulo ~0 (ms). */
    public static final long AUTO_MIN_MS = 100L;
    /** Acréscimo do giro automático para 180° (ms): 100 + 150 = 250 ms no máximo. */
    public static final long AUTO_EXTRA_MS = 150L;
    /** Ângulo a partir do qual o giro automático deixa de crescer (graus). */
    public static final double AUTO_MAX_ANGLE = 180.0;
    /** Abaixo deste ângulo (graus) o giro automático é instantâneo. */
    public static final double INSTANT_ANGLE = 0.5;
    /** Limite de um duration_ms pedido explicitamente (ms). */
    public static final long MAX_DURATION_MS = 5000L;

    private AimMath() {
    }

    /** Ângulo equivalente em [-180, 180) (mesma conta de {@code Mth.wrapDegrees(float)}). */
    public static float wrapDegrees(float degrees) {
        float wrapped = degrees % 360.0F;
        if (wrapped >= 180.0F) {
            wrapped -= 360.0F;
        }
        if (wrapped < -180.0F) {
            wrapped += 360.0F;
        }
        return wrapped;
    }

    /** Quanto girar de {@code from} até {@code to} pelo caminho mais curto, em [-180, 180). */
    public static float shortestYawDelta(float from, float to) {
        return wrapDegrees(to - from);
    }

    /**
     * Tamanho do giro: {@code min(180, sqrt(dYaw² + dPitch²))}, com {@code dYaw} pelo caminho mais
     * curto.
     */
    public static double angle(float dYaw, float dPitch) {
        double yaw = wrapDegrees(dYaw);
        double pitch = dPitch;
        return Math.min(AUTO_MAX_ANGLE, Math.sqrt(yaw * yaw + pitch * pitch));
    }

    /**
     * Duração do giro em ms (0 = instantâneo). Sem {@code duration_ms} ({@code hasRequested} false):
     * automático pelo ângulo, {@code 100 + 150 × ângulo/180} (100 a 250 ms), instantâneo abaixo de
     * 0,5°. Com {@code duration_ms}: ≤ 0 = instantâneo; > 0 = esse tempo, limitado a 5000 ms.
     */
    public static long durationMs(boolean hasRequested, long requestedMs, float dYaw, float dPitch) {
        if (hasRequested) {
            return requestedMs <= 0L ? 0L : Math.min(requestedMs, MAX_DURATION_MS);
        }
        double angle = angle(dYaw, dPitch);
        if (!(angle >= INSTANT_ANGLE)) {
            return 0L; // também cobre NaN
        }
        return Math.round(AUTO_MIN_MS + AUTO_EXTRA_MS * angle / AUTO_MAX_ANGLE);
    }

    /** Fração do tempo já decorrido, em [0, 1] (duração ≤ 0 = já terminou). */
    public static double progress(long elapsedNanos, long durationNanos) {
        if (durationNanos <= 0L || elapsedNanos >= durationNanos) {
            return 1.0;
        }
        if (elapsedNanos <= 0L) {
            return 0.0;
        }
        return (double) elapsedNanos / (double) durationNanos;
    }

    /**
     * Curva ease-in-out cúbica: 0 → 0, 0,5 → 0,5, 1 → 1, com velocidade nula nas pontas (acelera
     * no começo e freia no fim). Fora de [0, 1] (ou NaN) fica presa às pontas.
     */
    public static double easeInOut(double t) {
        if (!(t > 0.0)) {
            return 0.0;
        }
        if (t >= 1.0) {
            return 1.0;
        }
        if (t < 0.5) {
            return 4.0 * t * t * t;
        }
        double u = 2.0 - 2.0 * t;
        return 1.0 - u * u * u / 2.0;
    }

    /** {@code from + (to - from) × k}; com {@code k ≥ 1} devolve exatamente {@code to}. */
    public static float lerp(double k, float from, float to) {
        if (k >= 1.0) {
            return to;
        }
        if (k <= 0.0) {
            return from;
        }
        return (float) (from + ((double) to - (double) from) * k);
    }
}
