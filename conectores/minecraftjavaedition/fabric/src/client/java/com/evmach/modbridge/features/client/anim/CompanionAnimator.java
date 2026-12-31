package com.evmach.modbridge.features.client.anim;

import com.evmach.modbridge.features.client.CompanionModel;
import com.evmach.modbridge.features.client.CompanionRenderState;
import java.util.function.Function;
import net.minecraft.client.model.geom.ModelPart;

/**
 * Aplica a pose do companheiro a cada quadro: olhar da cabeça, base procedural (idle + walk
 * guiados pelo balanço dos membros e pela idade) e, por cima, a animação explícita sincronizada
 * pelo servidor (com transição suave a partir da anterior). Animações marcadas como "override"
 * (sentar, dançar, comemorar) desligam a base procedural enquanto tocam.
 */
public final class CompanionAnimator {
    private static final float DEG_TO_RAD = (float) (Math.PI / 180.0);

    private CompanionAnimator() {
    }

    public static void animate(CompanionModel model, CompanionRenderState s) {
        Function<String, ModelPart> parts = model.partLookup();

        // 1. olhar (relativo ao corpo)
        ModelPart head = model.head();
        head.yRot += s.yRot * DEG_TO_RAD;
        head.xRot += s.xRot * DEG_TO_RAD;

        // 2. base procedural (desligado, protocolo 1.6: a pose sentada também a substitui)
        float shutdown = Math.max(0.0F, Math.min(1.0F, s.shutdownWeight));
        float suppress = shutdown;
        if (s.animation != null && s.animation.override()) {
            suppress = Math.max(suppress, s.animationWeight);
        }
        if (s.previousAnimation != null && s.previousAnimation.override()) {
            suppress = Math.max(suppress, s.previousAnimationWeight);
        }
        float base = 1.0F - Math.min(1.0F, suppress);
        if (base > 0.0F) {
            float walkWeight = Math.max(0.0F, Math.min(1.0F, s.walkWeight));
            KeyframeAnimation idle = CompanionAnimations.get("idle");
            if (idle != null) {
                idle.apply(parts, idle.localTime(s.ageInTicks / 20.0F, KeyframeAnimation.LoopMode.LOOP),
                        (1.0F - walkWeight) * base);
            }
            KeyframeAnimation walk = CompanionAnimations.get("walk");
            if (walk != null && walkWeight > 0.0F) {
                walk.apply(parts, s.walkTime, walkWeight * base);
            }
        }

        // 3. animações explícitas (a anterior sumindo, a atual entrando); somem enquanto ele desliga
        float keep = 1.0F - shutdown;
        if (s.previousAnimation != null && s.previousAnimationWeight * keep > 0.0F) {
            s.previousAnimation.apply(parts, s.previousAnimationTime, s.previousAnimationWeight * keep);
        }
        if (s.animation != null && s.animationWeight * keep > 0.0F) {
            s.animation.apply(parts, s.animationTime, s.animationWeight * keep);
        }

        // 4. desligado (protocolo 1.6): sentado, cabeça caída
        CompanionPoses.applyShutdown(parts, shutdown, s.headDropWeight);
    }
}
