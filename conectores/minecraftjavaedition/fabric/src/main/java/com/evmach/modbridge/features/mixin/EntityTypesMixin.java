package com.evmach.modbridge.features.mixin;

import com.evmach.modbridge.features.companion.CompanionEntities;
import net.minecraft.world.entity.EntityTypes;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

/**
 * Registra {@code modbridge:companion} no fim do inicializador estático de {@code EntityTypes}.
 * Ele roda dentro de {@code BuiltInRegistries.bootStrap()} (createContents), antes do congelamento
 * dos registros: sem Fabric API não existe outro momento em que o registro aceite entradas.
 */
@Mixin(EntityTypes.class)
public abstract class EntityTypesMixin {
    @Inject(method = "<clinit>", at = @At("TAIL"))
    private static void modbridge$registerCompanion(CallbackInfo ci) {
        CompanionEntities.register();
    }
}
