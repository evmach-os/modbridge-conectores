package com.evmach.modbridge.server.relay;

import java.util.Set;
import java.util.UUID;

import net.minecraft.server.level.ServerPlayer;
import net.minecraft.server.network.ServerGamePacketListenerImpl;

/**
 * Um jogador com o mod que completou o handshake do relé. Só na thread do servidor (exceto os campos
 * voláteis lidos pelo rastreamento de entidades, que também roda na thread do servidor).
 */
final class RelaySession {
    final UUID playerId;
    final String playerName;
    /** A conexão é a identidade da sessão: sobrevive ao respawn (novo ServerPlayer), muda ao reconectar. */
    final ServerGamePacketListenerImpl connection;
    final String clientModVersion;
    final boolean companionIdMatch;

    volatile ServerPlayer player;
    volatile Set<String> groups;
    volatile boolean wantEvents;
    /** Protocolo 1.10: o cliente toca a voz das companheiras. */
    volatile boolean voice;
    String lastPermissionKey = "";
    Set<String> lastOwned = Set.of();
    int inboundPending;

    RelaySession(ServerPlayer player, String clientModVersion, boolean companionIdMatch, Set<String> groups,
            boolean wantEvents) {
        this.playerId = player.getUUID();
        this.playerName = player.getName().getString();
        this.connection = player.connection;
        this.player = player;
        this.clientModVersion = clientModVersion;
        this.companionIdMatch = companionIdMatch;
        this.groups = groups;
        this.wantEvents = wantEvents;
    }

    boolean has(String group) {
        return groups.contains(group);
    }

    @Override
    public String toString() {
        return playerName + " (" + playerId + ")";
    }
}
