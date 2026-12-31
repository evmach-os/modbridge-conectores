package com.evmach.modbridge.features.mixin;

import com.evmach.modbridge.features.companion.CompanionEntities;
import net.minecraft.world.entity.EntityType;
import net.minecraft.world.entity.LivingEntity;
import net.minecraft.world.entity.ai.attributes.AttributeSupplier;
import net.minecraft.world.entity.ai.attributes.DefaultAttributes;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfoReturnable;

/** Atributos padrão do companheiro sem Fabric API (o mapa vanilla é um ImmutableMap). */
@Mixin(DefaultAttributes.class)
public abstract class DefaultAttributesMixin {
    @Inject(method = "getSupplier", at = @At("HEAD"), cancellable = true)
    private static void modbridge$companionSupplier(EntityType<? extends LivingEntity> type,
                                                    CallbackInfoReturnable<AttributeSupplier> cir) {
        if (CompanionEntities.isCompanionType(type)) {
            cir.setReturnValue(CompanionEntities.attributes());
        }
    }

    @Inject(method = "hasSupplier", at = @At("HEAD"), cancellable = true)
    private static void modbridge$companionHasSupplier(EntityType<?> type, CallbackInfoReturnable<Boolean> cir) {
        if (CompanionEntities.isCompanionType(type)) {
            cir.setReturnValue(true);
        }
    }
}
