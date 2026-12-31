package com.evmach.modbridge.client.mixin;

import java.util.function.Consumer;

import com.evmach.modbridge.client.resources.ModResourcePacks;

import net.minecraft.server.packs.PackType;
import net.minecraft.server.packs.repository.BuiltInPackSource;
import net.minecraft.server.packs.repository.Pack;
import org.spongepowered.asm.mixin.Final;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.Shadow;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

/** Acrescenta o pack de recursos do mod à fonte embutida de resource packs do cliente. */
@Mixin(BuiltInPackSource.class)
public abstract class BuiltInPackSourceMixin {
    @Shadow
    @Final
    private PackType packType;

    @Inject(method = "loadPacks(Ljava/util/function/Consumer;)V", at = @At("TAIL"))
    private void modbridge$addModResources(Consumer<Pack> consumer, CallbackInfo ci) {
        if (this.packType == PackType.CLIENT_RESOURCES) {
            ModResourcePacks.create().forEach(consumer);
        }
    }
}
