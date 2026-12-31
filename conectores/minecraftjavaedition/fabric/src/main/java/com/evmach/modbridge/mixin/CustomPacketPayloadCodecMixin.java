package com.evmach.modbridge.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfoReturnable;

import com.evmach.modbridge.relay.RelayPayload;

import net.minecraft.network.codec.StreamCodec;
import net.minecraft.resources.Identifier;

/**
 * Registra o payload {@code modbridge:link} em todos os codecs de custom payload (clientbound de jogo
 * e configuração, serverbound), sem Fabric API.
 *
 * <p>Alvo: a classe anônima devolvida por {@code CustomPacketPayload.codec(FallbackProvider, List)},
 * método privado {@code findCodec(Identifier)}, que procura o codec pelo id (tabela vanilla, senão o
 * fallback que descarta). Com o Fabric API presente, o {@code CustomPayloadStreamCodecMixin} dele
 * envolve as chamadas a {@code findCodec} em {@code decode}/{@code writeCap}: consulta o registro do
 * Fabric primeiro (que não conhece este id) e então chama o original, onde este inject responde.
 */
@Mixin(targets = "net.minecraft.network.protocol.common.custom.CustomPacketPayload$1", priority = 1100)
public abstract class CustomPacketPayloadCodecMixin {
    @Inject(
            method = "findCodec(Lnet/minecraft/resources/Identifier;)Lnet/minecraft/network/codec/StreamCodec;",
            at = @At("HEAD"),
            cancellable = true)
    private void modbridge$findRelayCodec(Identifier id, CallbackInfoReturnable<StreamCodec<?, ?>> cir) {
        if (RelayPayload.ID.equals(id)) {
            cir.setReturnValue(RelayPayload.CODEC);
        }
    }
}
