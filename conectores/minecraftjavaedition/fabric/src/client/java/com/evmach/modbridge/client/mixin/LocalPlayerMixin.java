package com.evmach.modbridge.client.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

import com.evmach.modbridge.client.hooks.ClientHooks;

import net.minecraft.client.player.LocalPlayer;

/**
 * Logo depois de {@code this.input.tick()} em LocalPlayer#aiStep: se houver movimento vindo do
 * ModBridge, ele substitui as teclas e o vetor de movimento deste tick (funciona com qualquer
 * implementação de ClientInput).
 */
@Mixin(value = LocalPlayer.class, priority = 1100)
public abstract class LocalPlayerMixin {
    @Inject(
            method = "aiStep()V",
            at = @At(
                    value = "INVOKE",
                    target = "Lnet/minecraft/client/player/ClientInput;tick()V",
                    shift = At.Shift.AFTER))
    private void modbridge$afterInputTick(CallbackInfo ci) {
        ClientHooks.onInputTick((LocalPlayer) (Object) this);
    }
}
