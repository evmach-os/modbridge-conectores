package com.evmach.modbridge.features.client.anim;

import static com.evmach.modbridge.features.client.anim.KeyframeAnimation.Channel.POSITION;
import static com.evmach.modbridge.features.client.anim.KeyframeAnimation.Channel.ROTATION;
import static com.evmach.modbridge.features.client.anim.KeyframeAnimation.Interpolation.LINEAR;
import static com.evmach.modbridge.features.client.anim.KeyframeAnimation.kf;

import java.util.function.Function;
import net.minecraft.client.model.geom.ModelPart;

/**
 * Poses do mod que não vêm do Blockbench (escritas à mão; {@link CompanionAnimations} é gerado).
 * Valores na convenção do Blockbench (graus / pixels), como as animações geradas.
 *
 * <p>Protocolo 1.6 — desligado: sentado no chão (como "sit"), corpo caído para a frente, braços soltos,
 * cabeça caída e antena tombada. O renderer calcula os pesos pelo estado de energia sincronizado:
 * desligando, ele senta e a cabeça cai; inicializando, a cabeça levanta; religado, ele levanta.
 */
public final class CompanionPoses {
    /** Corpo do desligado (substitui a base procedural e as animações enquanto pesa). */
    public static final KeyframeAnimation SHUTDOWN_BODY =
            KeyframeAnimation.builder("shutdown", 0.0F, KeyframeAnimation.LoopMode.HOLD, true)
                    .add("root", POSITION, kf(0.0F, 0.0F, -10.0F, 0.0F, LINEAR))
                    .add("right_leg", ROTATION, kf(0.0F, 90.0F, -10.0F, 0.0F, LINEAR))
                    .add("left_leg", ROTATION, kf(0.0F, 90.0F, 10.0F, 0.0F, LINEAR))
                    .add("body", ROTATION, kf(0.0F, -12.0F, 0.0F, 0.0F, LINEAR))
                    .add("right_arm", ROTATION, kf(0.0F, 12.0F, 0.0F, 10.0F, LINEAR))
                    .add("left_arm", ROTATION, kf(0.0F, 12.0F, 0.0F, -10.0F, LINEAR))
                    .build();

    /** Cabeça caída e antena tombada (peso próprio: levanta durante o "inicializando"). */
    public static final KeyframeAnimation SHUTDOWN_HEAD =
            KeyframeAnimation.builder("shutdown_head", 0.0F, KeyframeAnimation.LoopMode.HOLD, true)
                    .add("head", ROTATION, kf(0.0F, -32.0F, 0.0F, -6.0F, LINEAR))
                    .add("antenna", ROTATION, kf(0.0F, 0.0F, 0.0F, 28.0F, LINEAR))
                    .build();

    private CompanionPoses() {
    }

    /** Soma a pose de desligado (pesos 0..1) à pose atual das partes. */
    public static void applyShutdown(Function<String, ModelPart> parts, float bodyWeight, float headWeight) {
        if (bodyWeight > 0.0F) {
            SHUTDOWN_BODY.apply(parts, 0.0F, Math.min(1.0F, bodyWeight));
        }
        if (headWeight > 0.0F) {
            SHUTDOWN_HEAD.apply(parts, 0.0F, Math.min(1.0F, headWeight));
        }
    }
}
