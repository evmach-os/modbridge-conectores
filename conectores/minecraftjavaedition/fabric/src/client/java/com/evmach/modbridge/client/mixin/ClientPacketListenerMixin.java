package com.evmach.modbridge.client.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

import com.evmach.modbridge.client.hooks.ClientHooks;
import com.evmach.modbridge.relay.RelayPayload;

import net.minecraft.client.multiplayer.ClientPacketListener;
import net.minecraft.network.protocol.common.custom.CustomPacketPayload;

/**
 * Recebe o payload {@code modbridge:link} do relé multiplayer. O vanilla chega aqui (na thread do
 * cliente, depois de {@code ensureRunningOnSameThread}) com todo payload que não é marca nem foi
 * tratado antes (o Fabric API, se presente, trata só os canais registrados nele); sem este inject o
 * vanilla só registraria "Unknown custom packet payload".
 */
@Mixin(value = ClientPacketListener.class, priority = 1100)
public abstract class ClientPacketListenerMixin {
    @Inject(
            method = "handleCustomPayload(Lnet/minecraft/network/protocol/common/custom/CustomPacketPayload;)V",
            at = @At("HEAD"),
            cancellable = true)
    private void modbridge$onCustomPayload(CustomPacketPayload payload, CallbackInfo ci) {
        if (payload instanceof RelayPayload relay) {
            ClientHooks.onRelayPayload(relay.data());
            ci.cancel();
        }
    }
}
