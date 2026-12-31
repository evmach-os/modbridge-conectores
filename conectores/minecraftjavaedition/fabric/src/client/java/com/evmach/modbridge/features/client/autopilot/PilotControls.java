package com.evmach.modbridge.features.client.autopilot;

import com.evmach.modbridge.client.mixin.ClientInputAccessor;

import net.minecraft.client.Minecraft;
import net.minecraft.client.player.ClientInput;
import net.minecraft.client.player.LocalPlayer;
import net.minecraft.world.entity.player.Input;
import net.minecraft.world.phys.Vec2;

/**
 * As "teclas" do piloto automático. Enquanto uma tarefa roda ({@link #engaged}), substituem as do teclado logo depois
 * de {@code ClientInput#tick} (o mesmo ponto do {@code set_movement}): frente/trás/lados, pulo, agachar e correr. A
 * direção pedida é do mundo (para onde andar); a conversão para frente/lado usa a rotação real do jogador naquele
 * tick, então ele anda para o lugar certo mesmo antes de a mira terminar de virar. O botão de usar (comer) é segurado
 * pela {@code KeyMapping} do vanilla, como o {@code use_item} com {@code hold_ms}.
 */
final class PilotControls {
    /** Componente mínimo (frente ou lado) para a tecla contar como apertada. */
    private static final float KEY_THRESHOLD = 0.35F;

    private boolean engaged;
    private boolean moving;
    private double moveX;
    private double moveZ;
    boolean jump;
    boolean sneak;
    boolean sprint;
    /** Segurando o botão de usar (comer). */
    private boolean holdingUse;

    /** Uma tarefa assumiu as teclas (até {@link #release}). */
    void engage() {
        engaged = true;
        halt();
    }

    boolean engaged() {
        return engaged;
    }

    /** Para de andar (sem soltar o controle: as teclas continuam do piloto, todas soltas). */
    void halt() {
        moving = false;
        moveX = 0.0;
        moveZ = 0.0;
        jump = false;
        sneak = false;
        sprint = false;
    }

    /** Anda na direção (dx, dz) do mundo; comprimento qualquer (> 0). */
    void moveToward(double dx, double dz) {
        double len = Math.sqrt(dx * dx + dz * dz);
        if (len < 1.0E-6) {
            moving = false;
            return;
        }
        moving = true;
        moveX = dx / len;
        moveZ = dz / len;
    }

    boolean moving() {
        return moving;
    }

    /** Segura (ou solta) o botão de usar; reaplicado a cada tick enquanto segurado. */
    void holdUse(Minecraft minecraft, boolean hold) {
        holdingUse = hold;
        minecraft.options.keyUse.setDown(hold);
    }

    /**
     * Começo do tick do cliente (antes de {@code Minecraft#handleKeybinds}): mantém o botão de usar apertado, como o
     * vanilla espera para não soltar o item em uso.
     */
    void tick(Minecraft minecraft) {
        if (holdingUse) {
            minecraft.options.keyUse.setDown(true);
        }
    }

    /** Solta tudo e devolve as teclas ao jogador (fim da tarefa, stop, saída do mundo). */
    void release(Minecraft minecraft) {
        halt();
        engaged = false;
        if (holdingUse) {
            holdingUse = false;
            if (minecraft != null) {
                minecraft.options.keyUse.setDown(false);
            }
        }
    }

    /**
     * Logo depois de {@code ClientInput#tick} no {@code LocalPlayer#aiStep}: troca as teclas e o vetor de movimento
     * deste tick pelos do piloto. A direção do mundo vira frente/lado pela rotação atual (inverso de
     * {@code Entity#getInputVector}: x do vetor = lado esquerdo, y = frente).
     */
    void applyTo(LocalPlayer player) {
        if (!engaged) {
            return;
        }
        ClientInput input = player.input;
        if (input == null) {
            return;
        }
        float forward = 0.0F;
        float left = 0.0F;
        if (moving) {
            double yaw = Math.toRadians(player.getYRot());
            double sin = Math.sin(yaw);
            double cos = Math.cos(yaw);
            double f = moveZ * cos - moveX * sin;
            double l = moveX * cos + moveZ * sin;
            double len = Math.sqrt(f * f + l * l);
            if (len > 1.0E-6 && f >= 0.0) {
                forward = (float) (f / len);
                left = (float) (l / len);
            }
            // Mais de 90° fora da frente: vira primeiro (a mira já está girando para lá), sem andar de costas.
        }
        boolean keyForward = forward > KEY_THRESHOLD;
        boolean keyBackward = forward < -KEY_THRESHOLD;
        boolean keyLeft = left > KEY_THRESHOLD;
        boolean keyRight = left < -KEY_THRESHOLD;
        input.keyPresses = new Input(keyForward, keyBackward, keyLeft, keyRight, jump, sneak, sprint && keyForward);
        ((ClientInputAccessor) input).modbridge$setMoveVector(new Vec2(left, forward));
    }
}
