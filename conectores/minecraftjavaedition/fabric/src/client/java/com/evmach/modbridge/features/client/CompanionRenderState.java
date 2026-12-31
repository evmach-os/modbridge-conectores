package com.evmach.modbridge.features.client;

import com.evmach.modbridge.features.client.anim.KeyframeAnimation;
import net.minecraft.client.renderer.entity.state.ArmedEntityRenderState;
import net.minecraft.resources.Identifier;

/**
 * Estado de render do companheiro (26.x: o renderer extrai tudo para cá antes de desenhar).
 * Estende {@link ArmedEntityRenderState} para a camada de item na mão.
 */
public class CompanionRenderState extends ArmedEntityRenderState {
    /** Animação explícita atual (null = nenhuma) e o tempo local dela, em segundos. */
    public KeyframeAnimation animation;
    public float animationTime;
    public float animationWeight;

    /** Animação anterior, que some em ~0,2 s (transição suave). */
    public KeyframeAnimation previousAnimation;
    public float previousAnimationTime;
    public float previousAnimationWeight;

    /** Fase da caminhada (segundos dentro da animação "walk") e peso dela (0..1). */
    public float walkTime;
    public float walkWeight;

    /** Textura do corpo pela cor (CompanionExpression.skin): companion_&lt;cor&gt;.png ou companion.png (padrão). */
    public Identifier skinTexture = CompanionRenderer.TEXTURE;

    /** Protocolo 1.6: quadro da expressão na viseira e antena acesa (camada emissiva; null = apagada). */
    public Identifier faceTexture;
    public Identifier antennaTexture;

    /** Protocolo 1.6, desligado: peso da pose sentada (0..1) e da cabeça caída (0..1). */
    public float shutdownWeight;
    public float headDropWeight;
}
