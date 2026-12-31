package com.evmach.modbridge.client.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

import com.evmach.modbridge.client.hooks.ClientHooks;

import net.minecraft.client.Minecraft;

/** Tick do cliente: abre/fecha o link SIDE_CLIENT e aplica os comandos antes do tick do jogador. */
@Mixin(value = Minecraft.class, priority = 1100)
public abstract class MinecraftMixin {
    @Inject(method = "tick()V", at = @At("HEAD"))
    private void modbridge$onTick(CallbackInfo ci) {
        ClientHooks.onClientTick((Minecraft) (Object) this);
    }
}
