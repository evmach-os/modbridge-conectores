package com.evmach.modbridge.features.client.autopilot;

import com.evmach.modbridge.client.AimMath;

import net.minecraft.client.player.LocalPlayer;
import net.minecraft.util.Mth;
import net.minecraft.world.phys.Vec3;

/**
 * Mira suave do piloto automático: a mesma curva do {@code look} (protocolo 1.3, {@link AimMath}: 100 a 250 ms pelo
 * ângulo, acelera e freia), só que acompanhando um ponto que muda (o próximo ponto do caminho, a face do bloco). Um
 * salto grande do alvo (mais de {@link #RETWEEN_DEG}) começa um giro novo a partir da rotação atual; desvios pequenos
 * (o alvo andando enquanto o jogador anda) seguem direto. Avança a cada quadro (fim de
 * {@code MouseHandler#handleAccumulatedMovement}, depois do mouse: o piloto prevalece) e a cada tick (janela sem
 * quadros). Só na thread do cliente.
 */
final class PilotAim {
    /** Acima disto (graus) o alvo "saltou": novo giro suave em vez de seguir direto. */
    static final float RETWEEN_DEG = 6.0F;
    /** Mira "assentada": a até isto (graus) do alvo e sem giro em andamento. */
    static final float SETTLED_DEG = 2.0F;

    private LocalPlayer player;
    private Vec3 point;
    private float minPitch = -90.0F;
    private float maxPitch = 90.0F;

    private boolean tweening;
    private long startNanos;
    private long durationNanos;
    private float startYaw;
    private float startPitch;
    private float targetYaw;
    private float targetPitch;

    private boolean hasDesired;
    private float desiredYaw;
    private float desiredPitch;

    /** Mira em {@code point} (olhos do jogador → ponto), com o pitch limitado a [minPitch, maxPitch]. */
    void lookAt(LocalPlayer player, Vec3 point, float minPitch, float maxPitch) {
        if (this.player != player) {
            tweening = false;
            hasDesired = false;
        }
        this.player = player;
        this.point = point;
        this.minPitch = Math.max(-90.0F, minPitch);
        this.maxPitch = Math.min(90.0F, maxPitch);
    }

    void lookAt(LocalPlayer player, Vec3 point) {
        lookAt(player, point, -90.0F, 90.0F);
    }

    /** Solta a câmera (fim da tarefa): o mouse volta a mandar. */
    void clear() {
        point = null;
        player = null;
        tweening = false;
        hasDesired = false;
    }

    boolean active() {
        return point != null;
    }

    /**
     * true quando a câmera já está no alvo (sem giro em andamento e a até {@link #SETTLED_DEG}): o mine começa a
     * bater e o place a usar só depois disto.
     */
    boolean settled(LocalPlayer player) {
        if (point == null || tweening || !hasDesired || player != this.player) {
            return false;
        }
        return Math.abs(Mth.wrapDegrees(player.getYRot() - desiredYaw)) <= SETTLED_DEG
                && Math.abs(player.getXRot() - desiredPitch) <= SETTLED_DEG;
    }

    /** Avança a mira até agora. {@code partialTick} interpola a posição dos olhos como no quadro. */
    void advance(LocalPlayer current, float partialTick) {
        if (point == null || current == null || current != player) {
            return;
        }
        float[] rotation = rotationTo(current.getEyePosition(partialTick), point);
        if (!Float.isFinite(rotation[0]) || !Float.isFinite(rotation[1])) {
            return;
        }
        float currentYaw = current.getYRot();
        float currentPitch = current.getXRot();
        float yaw = currentYaw + Mth.wrapDegrees(rotation[0] - currentYaw);
        float pitch = clamp(rotation[1], minPitch, maxPitch);
        desiredYaw = yaw;
        desiredPitch = pitch;
        hasDesired = true;
        long now = System.nanoTime();
        if (tweening) {
            // O alvo anda durante o giro: perto do alvo anterior (sem saltos de 360°).
            targetYaw = targetYaw + Mth.wrapDegrees(yaw - targetYaw);
            targetPitch = pitch;
            long elapsed = now - startNanos;
            double k = AimMath.easeInOut(AimMath.progress(elapsed, durationNanos));
            apply(current, AimMath.lerp(k, startYaw, targetYaw),
                    clamp(AimMath.lerp(k, startPitch, targetPitch), -90.0F, 90.0F));
            if (elapsed >= durationNanos) {
                tweening = false;
            }
            return;
        }
        float dYaw = yaw - currentYaw;
        float dPitch = pitch - currentPitch;
        if (Math.abs(dYaw) > RETWEEN_DEG || Math.abs(dPitch) > RETWEEN_DEG) {
            long ms = AimMath.durationMs(false, 0L, dYaw, dPitch);
            if (ms > 0L) {
                tweening = true;
                startNanos = now;
                durationNanos = ms * 1_000_000L;
                startYaw = currentYaw;
                startPitch = currentPitch;
                targetYaw = yaw;
                targetPitch = pitch;
                return; // k = 0 agora; o próximo quadro já anda
            }
        }
        apply(current, yaw, pitch);
    }

    /** Como {@code PlayerController#applyRotation}: rotação de uma vez, sem interpolar entre ticks. */
    private static void apply(LocalPlayer player, float yaw, float pitch) {
        player.setYRot(yaw);
        player.setXRot(pitch);
        player.setYHeadRot(yaw);
        player.yRotO = yaw;
        player.xRotO = pitch;
    }

    /** {yaw, pitch} (convenção do Minecraft) para olhar de {@code from} para {@code to}. */
    static float[] rotationTo(Vec3 from, Vec3 to) {
        double dx = to.x - from.x;
        double dy = to.y - from.y;
        double dz = to.z - from.z;
        double horizontal = Math.sqrt(dx * dx + dz * dz);
        float yaw = (float) (Mth.atan2(dz, dx) * (180.0 / Math.PI)) - 90.0F;
        float pitch = (float) (-(Mth.atan2(dy, horizontal) * (180.0 / Math.PI)));
        return new float[] {yaw, pitch};
    }

    static float clamp(float v, float min, float max) {
        return v < min ? min : (v > max ? max : v);
    }
}
