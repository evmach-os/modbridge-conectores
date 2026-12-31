package com.evmach.modbridge.features.client.mixin;

import com.evmach.modbridge.features.client.CompanionModel;
import java.util.HashMap;
import java.util.Map;
import net.minecraft.client.model.geom.LayerDefinitions;
import net.minecraft.client.model.geom.ModelLayerLocation;
import net.minecraft.client.model.geom.builders.LayerDefinition;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfoReturnable;

/**
 * Acrescenta a camada {@code modbridge:companion#main} ao mapa de {@code LayerDefinitions.createRoots()}
 * (que o EntityModelSet copia a cada recarga de recursos). Sem Fabric API.
 */
@Mixin(LayerDefinitions.class)
public abstract class LayerDefinitionsMixin {
    @Inject(method = "createRoots", at = @At("RETURN"), cancellable = true)
    private static void modbridge$addCompanionLayer(CallbackInfoReturnable<Map<ModelLayerLocation, LayerDefinition>> cir) {
        Map<ModelLayerLocation, LayerDefinition> original = cir.getReturnValue();
        if (original == null || original.containsKey(CompanionModel.LAYER)) {
            return;
        }
        Map<ModelLayerLocation, LayerDefinition> roots = new HashMap<>(original);
        roots.put(CompanionModel.LAYER, CompanionModel.createBodyLayer());
        cir.setReturnValue(roots);
    }
}
