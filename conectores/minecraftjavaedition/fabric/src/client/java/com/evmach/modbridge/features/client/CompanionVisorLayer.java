package com.evmach.modbridge.features.client;

import com.mojang.blaze3d.vertex.PoseStack;
import net.minecraft.client.renderer.SubmitNodeCollector;
import net.minecraft.client.renderer.entity.RenderLayerParent;
import net.minecraft.client.renderer.entity.layers.RenderLayer;
import net.minecraft.client.renderer.rendertype.RenderTypes;
import net.minecraft.client.renderer.texture.OverlayTexture;

/**
 * Camada emissiva do companheiro (protocolo 1.6): a expressão da viseira e a ponta acesa da antena, com
 * brilho próprio como os olhos da aranha ({@code RenderTypes.eyes}: sem iluminação, mistura translúcida,
 * desenhada depois do corpo com {@code order(1)}, igual ao {@code EyesLayer} vanilla). O modelo é o mesmo
 * do corpo; as texturas são transparentes fora da tela/da antena. Desligado = sem camada (viseira e
 * antena apagadas na textura base).
 */
public class CompanionVisorLayer extends RenderLayer<CompanionRenderState, CompanionModel> {
    public CompanionVisorLayer(RenderLayerParent<CompanionRenderState, CompanionModel> parent) {
        super(parent);
    }

    @Override
    public void submit(PoseStack poseStack, SubmitNodeCollector collector, int lightCoords, CompanionRenderState state,
                       float yRot, float xRot) {
        if (state.isInvisible) {
            return;
        }
        if (state.faceTexture != null) {
            collector.order(1).submitModel(this.getParentModel(), state, poseStack, RenderTypes.eyes(state.faceTexture),
                    lightCoords, OverlayTexture.NO_OVERLAY, state.outlineColor);
        }
        if (state.antennaTexture != null) {
            collector.order(1).submitModel(this.getParentModel(), state, poseStack, RenderTypes.eyes(state.antennaTexture),
                    lightCoords, OverlayTexture.NO_OVERLAY, state.outlineColor);
        }
    }
}
