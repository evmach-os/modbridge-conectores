package com.evmach.modbridge.relay;

import com.evmach.modbridge.protocol.v1.McRelay;

import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.network.FriendlyByteBuf;
import net.minecraft.network.codec.StreamCodec;
import net.minecraft.network.protocol.common.custom.CustomPacketPayload;
import net.minecraft.resources.Identifier;

/**
 * Custom payload {@code modbridge:link} (CONTRACTS.md §13.3): o corpo é um {@link McRelay} serializado,
 * sem prefixo. O codec só copia bytes (nunca interpreta protobuf na thread de rede); quem recebe faz
 * o parse depois, com try/catch.
 *
 * <p>Registrado nos codecs de custom payload por {@code mixin.CustomPacketPayloadCodecMixin} (sem
 * Fabric API); com o Fabric API presente, o registro dele não conhece este id e cai no codec vanilla,
 * onde o mixin responde.
 */
public record RelayPayload(byte[] data) implements CustomPacketPayload {
    public static final Identifier ID = Identifier.fromNamespaceAndPath("modbridge", "link");
    public static final CustomPacketPayload.Type<RelayPayload> TYPE = new CustomPacketPayload.Type<>(ID);

    /** Servidor -> cliente (o vanilla aceita até 1 048 576 bytes num ClientboundCustomPayloadPacket). */
    public static final int MAX_CLIENTBOUND_BYTES = 1_000_000;
    /** Cliente -> servidor (mesmo teto do vanilla para payloads desconhecidos: 32 767). */
    public static final int MAX_SERVERBOUND_BYTES = 32_000;
    /** Maior payload aceito na decodificação (qualquer direção). */
    public static final int MAX_DECODE_BYTES = 1_048_576;

    public static final StreamCodec<FriendlyByteBuf, RelayPayload> CODEC = StreamCodec.of(RelayPayload::write,
            RelayPayload::read);

    private static final Identifier COMPANION_ID = Identifier.fromNamespaceAndPath("modbridge", "companion");

    @Override
    public CustomPacketPayload.Type<RelayPayload> type() {
        return TYPE;
    }

    public static RelayPayload of(McRelay message) {
        return new RelayPayload(message.toByteArray());
    }

    private static void write(FriendlyByteBuf buf, RelayPayload payload) {
        buf.writeBytes(payload.data());
    }

    private static RelayPayload read(FriendlyByteBuf buf) {
        int length = buf.readableBytes();
        if (length < 0 || length > MAX_DECODE_BYTES) {
            throw new IllegalArgumentException("payload modbridge:link maior que " + MAX_DECODE_BYTES + " bytes");
        }
        byte[] data = new byte[length];
        buf.readBytes(data);
        return new RelayPayload(data);
    }

    /** Id numérico local de {@code modbridge:companion} no registro de tipos de entidade; -1 se ausente. */
    public static int companionTypeId() {
        try {
            if (!BuiltInRegistries.ENTITY_TYPE.containsKey(COMPANION_ID)) {
                return -1;
            }
            return BuiltInRegistries.ENTITY_TYPE.getId(BuiltInRegistries.ENTITY_TYPE.getValue(COMPANION_ID));
        } catch (RuntimeException e) {
            return -1;
        }
    }
}
