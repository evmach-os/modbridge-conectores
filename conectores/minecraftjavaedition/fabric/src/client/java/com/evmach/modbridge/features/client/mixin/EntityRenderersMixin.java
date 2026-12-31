package com.evmach.modbridge.features.client.mixin;

import com.evmach.modbridge.features.client.CompanionClientRegistration;
import net.minecraft.client.renderer.entity.EntityRendererProvider;
import net.minecraft.client.renderer.entity.EntityRenderers;
import net.minecraft.core.WritableRegistry;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

/** Registra o renderer do companheiro no fim de {@code EntityRenderers.bootstrap(WritableRegistry)}. */
@Mixin(EntityRenderers.class)
public abstract class EntityRenderersMixin {
    @Inject(method = "bootstrap", at = @At("TAIL"))
    private static void modbridge$registerCompanionRenderer(WritableRegistry<EntityRendererProvider<?>> registry,
                                                            CallbackInfo ci) {
        CompanionClientRegistration.registerRenderer(registry);
    }
}
