package com.evmach.modbridge.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

import com.evmach.modbridge.hooks.ServerHooks;

import net.minecraft.server.MinecraftServer;

/** Ciclo de vida do servidor (integrado ou dedicado): início, tick e parada. */
@Mixin(value = MinecraftServer.class, priority = 1100)
public abstract class MinecraftServerMixin {
    /** Depois de initServer() ter dado certo, logo antes do primeiro buildServerStatus(): servidor iniciado. */
    @Inject(
            method = "runServer()V",
            at = @At(
                    value = "INVOKE",
                    target = "Lnet/minecraft/server/MinecraftServer;buildServerStatus()Lnet/minecraft/network/protocol/status/ServerStatus;",
                    ordinal = 0))
    private void modbridge$onServerStarted(CallbackInfo ci) {
        ServerHooks.onServerStarted((MinecraftServer) (Object) this);
    }

    /**
     * Fim de cada iteração do laço do servidor. Diferente de tickServer, roda também quando o
     * servidor integrado está pausado (menu aberto), então comandos continuam sendo aplicados.
     */
    @Inject(method = "processPacketsAndTick(Z)V", at = @At("TAIL"))
    private void modbridge$onTick(boolean sprinting, CallbackInfo ci) {
        ServerHooks.onServerTick((MinecraftServer) (Object) this);
    }

    @Inject(method = "stopServer()V", at = @At("HEAD"))
    private void modbridge$onServerStopping(CallbackInfo ci) {
        ServerHooks.onServerStopping((MinecraftServer) (Object) this);
    }
}
