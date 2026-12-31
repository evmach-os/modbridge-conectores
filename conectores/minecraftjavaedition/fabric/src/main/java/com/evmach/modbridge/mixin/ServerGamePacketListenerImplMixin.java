package com.evmach.modbridge.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.Shadow;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

import com.evmach.modbridge.hooks.ServerHooks;
import com.evmach.modbridge.relay.RelayPayload;

import net.minecraft.network.chat.PlayerChatMessage;
import net.minecraft.network.protocol.common.ServerboundCustomPayloadPacket;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.server.network.ServerGamePacketListenerImpl;

/**
 * Evento player.chat (a mensagem já validada, no momento em que o servidor a transmite) e recepção
 * do payload {@code modbridge:link} do relé multiplayer.
 */
@Mixin(value = ServerGamePacketListenerImpl.class, priority = 1100)
public abstract class ServerGamePacketListenerImplMixin {
    @Shadow
    public ServerPlayer player;

    @Inject(method = "broadcastChatMessage(Lnet/minecraft/network/chat/PlayerChatMessage;)V", at = @At("HEAD"))
    private void modbridge$onBroadcastChat(PlayerChatMessage message, CallbackInfo ci) {
        ServerHooks.onPlayerChat(this.player, message.signedContent());
    }

    /**
     * Payload {@code modbridge:link}: só copia os bytes para a fila do relé (thread-safe) e cancela, em
     * qualquer thread (normalmente a de rede, antes do agendamento vanilla); o parse e a execução
     * acontecem no tick do servidor. Outros payloads seguem o caminho normal (vanilla/Fabric API).
     */
    @Inject(
            method = "handleCustomPayload(Lnet/minecraft/network/protocol/common/ServerboundCustomPayloadPacket;)V",
            at = @At("HEAD"),
            cancellable = true)
    private void modbridge$onCustomPayload(ServerboundCustomPayloadPacket packet, CallbackInfo ci) {
        if (packet.payload() instanceof RelayPayload relay) {
            ServerHooks.onRelayPayload(this.player, relay.data());
            ci.cancel();
        }
    }
}
