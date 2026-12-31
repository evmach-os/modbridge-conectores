package com.evmach.modbridge.client;

import java.util.UUID;

import com.evmach.modbridge.core.Values;
import com.evmach.modbridge.link.GameLinkConnection;
import com.evmach.modbridge.protocol.v1.CommandResult;
import com.evmach.modbridge.server.Results;

import net.minecraft.client.Minecraft;
import net.minecraft.client.player.LocalPlayer;
import net.minecraft.util.Mth;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.phys.Vec3;

/**
 * "Mira suave" do look: leva a rotação do jogador local até o alvo no tempo pedido, acelerando e
 * freando ({@link AimMath}). Avança a cada quadro (fim de MouseHandler#handleAccumulatedMovement,
 * depois do mouse, então a rotação do script prevalece durante o giro) e também no tick do cliente
 * (janela minimizada, sem quadros); o tempo é por relógio, então os dois juntos não aceleram nada.
 *
 * <p>Um giro por vez. A resposta do look só vai quando a mira termina, sempre com o
 * {@code request_id} do comando: OK no fim; OK com {@code replaced = true} se um look novo chegar
 * antes; UNAVAILABLE se o jogador sair do mundo (ou for trocado) ou o link parar. Tudo na thread do
 * cliente (render e tick são a mesma thread), sem locks.
 */
final class AimAnimation {
    private static Aim current;

    private AimAnimation() {
    }

    /** Giro em andamento e quem espera a resposta. */
    private static final class Aim {
        final GameLinkConnection link;
        final GameLinkConnection.Received received;
        final LocalPlayer player;
        final long startNanos;
        final long durationMs;
        final long durationNanos;
        final float startYaw;
        final float startPitch;
        /** Entidade acompanhada (entity_id), ou null. */
        final UUID entityId;
        /** Ponto olhado (position/entity_id; com entidade, a última posição conhecida dos olhos), ou null. */
        Vec3 point;
        /** Alvo do giro; com {@link #point} é recalculado a cada passo. */
        float targetYaw;
        float targetPitch;

        Aim(GameLinkConnection link, GameLinkConnection.Received received, LocalPlayer player, long durationMs,
                float targetYaw, float targetPitch, Vec3 point, UUID entityId) {
            this.link = link;
            this.received = received;
            this.player = player;
            this.startNanos = System.nanoTime();
            this.durationMs = durationMs;
            this.durationNanos = durationMs * 1_000_000L;
            this.startYaw = player.getYRot();
            this.startPitch = player.getXRot();
            this.entityId = entityId;
            this.point = point;
            // Pelo caminho mais curto (um delta de 270° gira 90° para o outro lado; o destino é o mesmo).
            this.targetYaw = startYaw + AimMath.shortestYawDelta(startYaw, targetYaw);
            this.targetPitch = targetPitch;
        }
    }

    static boolean isActive() {
        return current != null;
    }

    /**
     * Começa um giro da rotação atual do jogador até {@code targetYaw}/{@code targetPitch} (pitch já
     * limitado). Com {@code point}, o alvo é recalculado a cada passo a partir dos olhos do jogador;
     * com {@code entityId}, o ponto segue os olhos da entidade (se ela sumir, fica a última posição).
     */
    static void start(GameLinkConnection link, GameLinkConnection.Received received, LocalPlayer player,
            long durationMs, float targetYaw, float targetPitch, Vec3 point, UUID entityId) {
        supersede(player);
        current = new Aim(link, received, player, durationMs, targetYaw, targetPitch, point, entityId);
    }

    /**
     * Avança o giro até o instante atual; quando o tempo acaba, põe a câmera exatamente no alvo e
     * responde. {@code partialTick} interpola as posições (jogador e entidade) como no quadro.
     */
    static void advance(Minecraft minecraft, float partialTick) {
        Aim aim = current;
        if (aim == null) {
            return;
        }
        try {
            step(minecraft, aim, partialTick);
        } catch (RuntimeException | LinkageError e) {
            // Nunca deixa o look sem resposta (o erro segue para o log de quem chamou).
            if (current == aim) {
                current = null;
                reply(aim, Results.failure("erro no giro do look: " + e));
            }
            throw e;
        }
    }

    /**
     * Um look novo chegou: o giro em andamento para onde está e é respondido como substituído
     * (OK, {@code replaced = true}, rotação atual e o tempo que chegou a girar).
     */
    static void supersede(LocalPlayer player) {
        Aim aim = current;
        if (aim == null) {
            return;
        }
        current = null;
        long elapsedMs = Math.max(0L, (System.nanoTime() - aim.startNanos) / 1_000_000L);
        reply(aim, Results.ok(Results.reply()
                .putData("yaw", Values.of((double) Mth.wrapDegrees(player.getYRot())))
                .putData("pitch", Values.of((double) player.getXRot()))
                .putData("duration_ms", Values.of(Math.min(elapsedMs, aim.durationMs)))
                .putData("replaced", Values.of(true))
                .build()));
    }

    /** Cancela o giro em andamento (saiu do mundo, link parado): responde UNAVAILABLE e limpa. */
    static void abort(String reason) {
        Aim aim = current;
        if (aim == null) {
            return;
        }
        current = null;
        reply(aim, Results.unavailable(reason));
    }

    // ---------------------------------------------------------------- passo

    private static void step(Minecraft minecraft, Aim aim, float partialTick) {
        LocalPlayer player = minecraft.player;
        if (player == null || minecraft.level == null) {
            abort("o jogador saiu do mundo durante o giro do look");
            return;
        }
        if (player != aim.player) {
            abort("o jogador local foi trocado durante o giro do look (morte ou troca de dimensão)");
            return;
        }
        long elapsed = System.nanoTime() - aim.startNanos;
        if (aim.point != null) {
            retarget(minecraft, player, aim, partialTick);
        }
        double k = AimMath.easeInOut(AimMath.progress(elapsed, aim.durationNanos));
        float yaw = AimMath.lerp(k, aim.startYaw, aim.targetYaw);
        float pitch = PlayerController.clamp(AimMath.lerp(k, aim.startPitch, aim.targetPitch), -90.0F, 90.0F);
        PlayerController.applyRotation(player, yaw, pitch);
        if (elapsed >= aim.durationNanos) {
            current = null;
            reply(aim, PlayerController.lookResult(yaw, pitch, aim.durationMs));
        }
    }

    /** Recalcula o alvo a partir dos olhos do jogador (e da entidade, se ainda existir). */
    private static void retarget(Minecraft minecraft, LocalPlayer player, Aim aim, float partialTick) {
        if (aim.entityId != null) {
            Entity entity = minecraft.level.getEntity(aim.entityId);
            if (entity != null && !entity.isRemoved()) {
                aim.point = entity.getEyePosition(partialTick);
            }
        }
        float[] rotation = PlayerController.rotationTo(player.getEyePosition(partialTick), aim.point);
        if (Float.isFinite(rotation[0]) && Float.isFinite(rotation[1])) {
            // Perto do alvo anterior (não do início): o alvo anda sem saltos de 360° se a entidade der a volta.
            aim.targetYaw = PlayerController.nearestYaw(aim.targetYaw, rotation[0]);
            aim.targetPitch = PlayerController.clamp(rotation[1], -90.0F, 90.0F);
        }
    }

    private static void reply(Aim aim, CommandResult result) {
        aim.link.reply(aim.received, result.toBuilder()
                .setRequestId(aim.received.command().getRequestId())
                .build());
    }
}
