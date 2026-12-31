package com.evmach.modbridge.client.relay;

import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.Iterator;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.ConcurrentLinkedQueue;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicInteger;

import com.evmach.modbridge.client.voice.VoicePlayer;
import com.evmach.modbridge.compat.FabricApiCompat;
import com.evmach.modbridge.core.Capabilities;
import com.evmach.modbridge.core.Log;
import com.evmach.modbridge.core.ModBridgeCore;
import com.evmach.modbridge.link.GameLinkConnection;
import com.evmach.modbridge.protocol.v1.Capability;
import com.evmach.modbridge.protocol.v1.Command;
import com.evmach.modbridge.protocol.v1.CommandResult;
import com.evmach.modbridge.protocol.v1.Event;
import com.evmach.modbridge.protocol.v1.McClientHello;
import com.evmach.modbridge.protocol.v1.McClientState;
import com.evmach.modbridge.protocol.v1.McPermissionsChanged;
import com.evmach.modbridge.protocol.v1.McRelay;
import com.evmach.modbridge.protocol.v1.McRelayCommand;
import com.evmach.modbridge.protocol.v1.McRelayResult;
import com.evmach.modbridge.protocol.v1.McServerHelloAck;
import com.evmach.modbridge.protocol.v1.ProtocolVersion;
import com.evmach.modbridge.protocol.v1.Side;
import com.evmach.modbridge.protocol.v1.TickSnapshot;
import com.evmach.modbridge.relay.RelayGroups;
import com.evmach.modbridge.relay.RelayPayload;
import com.evmach.modbridge.relay.RelayProtos;
import com.evmach.modbridge.server.Results;
import com.evmach.modbridge.server.relay.VoiceRelay;
import com.google.protobuf.InvalidProtocolBufferException;

import net.minecraft.client.Minecraft;
import net.minecraft.client.multiplayer.ClientPacketListener;
import net.minecraft.network.protocol.common.ServerboundCustomPayloadPacket;

/**
 * Lado cliente do relé multiplayer (CONTRACTS.md §13.2/§13.3). Num servidor remoto (sem servidor
 * integrado; convidado de LAN também conta) manda o {@code McClientHello}; se o servidor tem o mod,
 * declara ao bridge as capacidades concedidas, repassa os comandos de servidor que o bridge manda ao
 * link cliente ({@code McRelayCommand}), devolve os resultados com o {@code request_id} original e
 * transforma os {@code McRelayEvents} em eventos do TickSnapshot do lado cliente.
 *
 * <p>Tudo na thread do cliente (Minecraft#tick), exceto {@link #onPayload} (enfileira) e
 * {@link #currentCapabilities} (lido pela thread de rede do link ao montar o Hello).
 *
 * <p>Gancho de teste: {@code -Dmodbridge.client.handshake=false} pula o handshake (o servidor trata
 * este cliente como sem o mod: o companheiro fica oculto).
 */
public final class ClientRelay {
    public static final String HANDSHAKE_PROPERTY = "modbridge.client.handshake";

    private static final long HELLO_RETRY_NANOS = TimeUnit.SECONDS.toNanos(5);
    private static final int HELLO_MAX_ATTEMPTS = 3;
    private static final int MAX_INBOUND = 1024;
    private static final int MAX_INBOUND_PER_TICK = 256;
    private static final int MAX_QUEUED_EVENTS = 8192;
    private static final int MAX_EVENTS_PER_SNAPSHOT = 2048;
    private static final long DEFAULT_COMMAND_TIMEOUT_MS = 2000L;
    /** Folga além do timeout do comando antes de esquecer um relé pendente. */
    private static final long PENDING_MARGIN_MS = 1000L;

    private enum State {
        /** Fora de um servidor remoto, ou esperando para mandar o hello. */
        IDLE,
        HELLO_SENT,
        /** O servidor tem o mod e respondeu o handshake. */
        ACTIVE,
        /** O servidor não respondeu (sem o mod, ou vanilla). */
        NO_SERVER_MOD,
        /** O servidor recusou o handshake (versão de protocolo). */
        REJECTED,
        /** Handshake desligado por -Dmodbridge.client.handshake=false. */
        DISABLED
    }

    private record Pending(GameLinkConnection link, GameLinkConnection.Received received, long deadlineNanos) {
    }

    private static final ConcurrentLinkedQueue<byte[]> INBOUND = new ConcurrentLinkedQueue<>();
    private static final AtomicInteger INBOUND_SIZE = new AtomicInteger();
    private static final Map<Long, Pending> PENDING = new HashMap<>();
    private static final ArrayDeque<Event> EVENTS = new ArrayDeque<>();

    private static volatile List<Capability> granted = List.of();
    private static volatile State state = State.IDLE;
    private static Object connectionKey;
    private static long helloSentAt;
    private static int helloAttempts;
    private static Set<String> groups = Set.of();
    private static Set<String> owned = Set.of();
    private static boolean wantEventsSent;
    private static boolean voiceSent;
    private static long nextRelayId = 1L;
    private static ClientSnapshotBuilder snapshots;
    private static boolean snapshotsSent;

    private ClientRelay() {
    }

    // ---------------------------------------------------------------- consultas

    /** true se o servidor atual tem o ModBridge e o handshake foi concluído. */
    public static boolean isActive() {
        return state == State.ACTIVE;
    }

    /** Operações do próprio personagem: sempre locais (PlayerController), nunca passam pelo relé. */
    public static boolean isClientOp(Command.OpCase op) {
        return switch (op) {
            case SET_MOVEMENT, LOOK, JUMP, USE_ITEM, ATTACK, CHAT, GET_INVENTORY, SELECT_SLOT, SWAP_HANDS -> true;
            default -> false;
        };
    }

    /** Capacidades do link cliente agora: as de cliente mais as concedidas pelo servidor (relé ativo). */
    public static List<Capability> currentCapabilities() {
        List<Capability> extra = granted;
        List<Capability> out = new ArrayList<>(Capabilities.client());
        if (state == State.ACTIVE) {
            out.addAll(extra);
        }
        return out;
    }

    /** Uma linha de status (logs). */
    public static String status() {
        return "relé " + state.name().toLowerCase(java.util.Locale.ROOT) + (state == State.ACTIVE ? " " + groups : "");
    }

    // ---------------------------------------------------------------- entrada (thread do cliente)

    /** Payload {@code modbridge:link} recebido do servidor. Só enfileira; tratado no próximo tick. */
    public static void onPayload(byte[] data) {
        if (data == null) {
            return;
        }
        if (INBOUND_SIZE.get() >= MAX_INBOUND) {
            Log.warnRateLimited("client-relay-inbound-full", 10_000L, "relé: fila de entrada do cliente cheia; payload descartado");
            return;
        }
        INBOUND.add(data);
        INBOUND_SIZE.incrementAndGet();
    }

    // ---------------------------------------------------------------- tick

    /** Início do tick do cliente, antes dos comandos: conexão atual, handshake e mensagens do servidor. */
    public static void tick(Minecraft minecraft, GameLinkConnection link) {
        boolean voice = VoicePlayer.ready();
        VoiceRelay.localClientReady = voice; // o servidor integrado lê daqui (o dono do mundo não faz handshake)
        ClientPacketListener connection = minecraft.getConnection();
        if (connection != connectionKey) {
            // Nova conexão (outro servidor) ou desconectou: encerra o relé da anterior.
            if (connectionKey != null) {
                end(link, "saiu do servidor");
            }
            connectionKey = connection;
            state = State.IDLE;
            helloAttempts = 0;
            clearInbound();
        }
        if (connection == null || minecraft.hasSingleplayerServer()) {
            // Fora de um mundo, ou singleplayer / LAN aberto por você (servidor integrado: link servidor direto).
            if (state == State.ACTIVE) {
                end(link, "sem servidor remoto");
            }
            clearInbound();
            return;
        }

        processInbound(minecraft, link);
        // Carregando o mundo / trocando de dimensão: mantém o relé, só não inicia o handshake ainda.
        boolean inWorld = minecraft.player != null && minecraft.level != null;

        switch (state) {
            case IDLE -> {
                if (!inWorld) {
                    return;
                }
                if (!handshakeEnabled()) {
                    state = State.DISABLED;
                    Log.info("relé: handshake desativado por -D{}=false; o servidor vai tratar este cliente como sem o mod",
                            HANDSHAKE_PROPERTY);
                } else {
                    sendHello(minecraft, link);
                }
            }
            case HELLO_SENT -> {
                if (System.nanoTime() - helloSentAt > HELLO_RETRY_NANOS) {
                    if (helloAttempts >= HELLO_MAX_ATTEMPTS) {
                        state = State.NO_SERVER_MOD;
                        Log.info("relé: o servidor não respondeu ao handshake; sem ModBridge no servidor (só as capacidades de cliente)");
                        tellPlayer(minecraft, "Este servidor não respondeu ao ModBridge (o mod não está lá ou o relé não "
                                + "respondeu): os parceiros dos outros jogadores ficam ocultos para você aqui.");
                    } else {
                        sendHello(minecraft, link);
                    }
                }
            }
            case ACTIVE -> {
                boolean want = link != null && link.isConnected();
                if (want != wantEventsSent || voice != voiceSent) {
                    wantEventsSent = want;
                    voiceSent = voice;
                    send(minecraft, McRelay.newBuilder()
                            .setClientState(McClientState.newBuilder().setWantEvents(want).setVoice(voice)).build());
                    if (!want) {
                        EVENTS.clear();
                    }
                }
                expirePending();
            }
            default -> {
            }
        }
    }

    /**
     * Repassa ao servidor um comando de servidor que o bridge mandou ao link cliente. Devolve null se
     * foi repassado (o resultado chega depois, com o {@code request_id} original), ou o erro imediato.
     */
    public static CommandResult forward(Minecraft minecraft, GameLinkConnection link, GameLinkConnection.Received received) {
        Command command = received.command();
        if (state != State.ACTIVE) {
            return Results.unavailable("operação de servidor indisponível: este cliente não está num servidor com "
                    + "ModBridge (relé inativo): " + command.getOpCase());
        }
        long relayId = nextRelayId++;
        McRelay message = McRelay.newBuilder()
                .setRelayCommand(McRelayCommand.newBuilder().setRelayId(relayId).setCommand(command))
                .build();
        if (message.getSerializedSize() > RelayPayload.MAX_SERVERBOUND_BYTES) {
            return Results.invalid("comando grande demais para o relé (" + message.getSerializedSize() + " bytes, máx. "
                    + RelayPayload.MAX_SERVERBOUND_BYTES + ")");
        }
        if (!send(minecraft, message)) {
            return Results.unavailable("sem conexão com o servidor");
        }
        long timeoutMs = command.getTimeoutMs() > 0L ? command.getTimeoutMs() : DEFAULT_COMMAND_TIMEOUT_MS;
        PENDING.put(relayId, new Pending(link, received,
                System.nanoTime() + TimeUnit.MILLISECONDS.toNanos(timeoutMs + PENDING_MARGIN_MS)));
        return null;
    }

    /** Fim do tick do cliente: no relé, manda o TickSnapshot do lado cliente (mundo do ClientLevel + eventos). */
    public static void sendSnapshot(Minecraft minecraft, GameLinkConnection link) {
        if (state != State.ACTIVE || link == null || !link.isConnected() || minecraft.level == null
                || minecraft.player == null) {
            return;
        }
        if (snapshots == null) {
            snapshots = new ClientSnapshotBuilder();
        }
        long gen = link.generation();
        boolean full = link.takeResync();
        try {
            List<Event> events = drainEvents(MAX_EVENTS_PER_SNAPSHOT);
            TickSnapshot.Builder snapshot = snapshots.build(minecraft, minecraft.level, full, events, owned);
            if (snapshot == null) {
                return;
            }
            if (link.sendSnapshot(snapshot.setSeq(link.nextSnapshotSeq()).build(), gen)) {
                snapshotsSent = true;
            }
        } catch (RuntimeException e) {
            link.requestResync();
            Log.errorRateLimited("client-snapshot", 10_000L, "relé: falha montando o TickSnapshot do cliente: {}",
                    e.toString());
        }
    }

    // ---------------------------------------------------------------- mensagens do servidor

    private static void processInbound(Minecraft minecraft, GameLinkConnection link) {
        int count = 0;
        byte[] data;
        while (count < MAX_INBOUND_PER_TICK && (data = INBOUND.poll()) != null) {
            INBOUND_SIZE.decrementAndGet();
            count++;
            McRelay msg;
            try {
                msg = McRelay.parseFrom(data);
            } catch (InvalidProtocolBufferException e) {
                Log.warnRateLimited("client-relay-parse", 10_000L, "relé: payload inválido do servidor: {}", e.getMessage());
                continue;
            }
            try {
                switch (msg.getMsgCase()) {
                    case SERVER_HELLO_ACK -> onHelloAck(minecraft, link, msg.getServerHelloAck());
                    case RELAY_RESULT -> onResult(msg.getRelayResult());
                    case RELAY_EVENTS -> onEvents(link, msg.getRelayEvents().getEventsList());
                    case PERMISSIONS_CHANGED -> onPermissionsChanged(link, msg.getPermissionsChanged());
                    case OWNED_ENTITIES -> owned = Set.copyOf(msg.getOwnedEntities().getIdsList());
                    default -> Log.debug("relé: mensagem {} do servidor ignorada", msg.getMsgCase());
                }
            } catch (RuntimeException e) {
                Log.errorRateLimited("client-relay-handle", 10_000L, "relé: erro tratando {}: {}", msg.getMsgCase(),
                        e.toString());
            }
        }
    }

    private static void onHelloAck(Minecraft minecraft, GameLinkConnection link, McServerHelloAck ack) {
        if (!ack.getAccepted()) {
            state = State.REJECTED;
            Log.warn("relé: o servidor recusou o handshake: {} (só as capacidades de cliente)", ack.getReason());
            tellPlayer(minecraft, "O servidor recusou o ModBridge (" + ack.getReason()
                    + "): os parceiros dos outros jogadores ficam ocultos para você aqui.");
            return;
        }
        boolean wasActive = state == State.ACTIVE;
        state = State.ACTIVE;
        groups = new LinkedHashSet<>(ack.getGroupsList());
        granted = grantedCapabilities(ack.getCapabilitiesList(), ack.getGroupsList(), ack.getReadScope());
        owned = Set.of();
        snapshots = new ClientSnapshotBuilder();
        snapshotsSent = false;
        wantEventsSent = ack.getAccepted() && link != null && link.isConnected();
        Log.info("relé: servidor com ModBridge {} (protocolo {}.{}); grupos concedidos {}; leitura {}; capacidades do relé {}",
                ack.getModVersion(), ack.getProtocolVersion().getMajor(), ack.getProtocolVersion().getMinor(), groups,
                ack.getReadScope(), names(granted));
        if (!ack.getCompanionIdMatch()) {
            Log.warn("relé: o id numérico de modbridge:companion difere do servidor; companheiros ficam ocultos para este cliente");
        }
        if (link != null) {
            link.updateCapabilities(currentCapabilities(), "servidor multiplayer com ModBridge: grupos " + groups);
            link.requestResync();
        }
        if (!wasActive) {
            // O estado de "quer eventos" mandado no hello pode ter mudado até o ack chegar.
            voiceSent = VoicePlayer.ready();
            send(minecraft, McRelay.newBuilder()
                    .setClientState(McClientState.newBuilder().setWantEvents(wantEventsSent)
                            .setVoice(voiceSent)).build());
        }
    }

    private static void onPermissionsChanged(GameLinkConnection link, McPermissionsChanged changed) {
        if (state != State.ACTIVE) {
            return;
        }
        groups = new LinkedHashSet<>(changed.getGroupsList());
        granted = grantedCapabilities(changed.getCapabilitiesList(), changed.getGroupsList(), changed.getReadScope());
        Log.info("relé: permissões mudaram ({}): grupos {}; capacidades do relé {}", changed.getReason(), groups,
                names(granted));
        if (link != null) {
            link.updateCapabilities(currentCapabilities(), "permissões do servidor mudaram: " + changed.getReason());
        }
    }

    private static void onResult(McRelayResult relayResult) {
        Pending pending = PENDING.remove(relayResult.getRelayId());
        if (pending == null) {
            return; // expirou (o bridge já desistiu) ou é de uma conexão anterior
        }
        CommandResult result = RelayProtos.strip(relayResult.getResult()).toBuilder()
                .setRequestId(pending.received().command().getRequestId())
                .build();
        pending.link().reply(pending.received(), result);
    }

    private static void onEvents(GameLinkConnection link, List<Event> events) {
        if (state != State.ACTIVE || link == null || !link.isConnected()) {
            return;
        }
        for (Event e : events) {
            if (EVENTS.size() >= MAX_QUEUED_EVENTS) {
                EVENTS.pollFirst();
                Log.warnRateLimited("client-relay-events-full", 10_000L, "relé: fila de eventos do cliente cheia; descartando os mais antigos");
            }
            EVENTS.addLast(RelayProtos.strip(e));
        }
    }

    // ---------------------------------------------------------------- internos

    private static boolean handshakeEnabled() {
        return !"false".equalsIgnoreCase(System.getProperty(HANDSHAKE_PROPERTY, "true").trim());
    }

    /** Aviso no chat do próprio jogador (só local, cinza): por que os parceiros não aparecem neste servidor. */
    private static void tellPlayer(Minecraft minecraft, String text) {
        try {
            if (minecraft.player != null) {
                minecraft.player.sendSystemMessage(net.minecraft.network.chat.Component.literal("[ModBridge] " + text)
                        .withStyle(net.minecraft.ChatFormatting.GRAY));
            }
        } catch (RuntimeException e) {
            Log.debug("relé: não deu para avisar no chat: {}", e.toString());
        }
    }

    private static void sendHello(Minecraft minecraft, GameLinkConnection link) {
        McClientHello hello = McClientHello.newBuilder()
                .setProtocolVersion(ProtocolVersion.newBuilder()
                        .setMajor(ModBridgeCore.PROTOCOL_MAJOR)
                        .setMinor(ModBridgeCore.PROTOCOL_MINOR))
                .setModVersion(ModBridgeCore.SHIM_VERSION)
                .setCompanionTypeId(RelayPayload.companionTypeId())
                .setGameVersion(ModBridgeCore.gameVersion())
                .setFabricApi(FabricApiCompat.isFabricApiPresent())
                .setWantEvents(link != null && link.isConnected())
                .setVoice(VoicePlayer.ready())
                // dados sincronizados do companheiro que este cliente conhece (o servidor oculta o companheiro se for
                // menor que o dele; ver CompanionEntity.SYNCED_DATA_VERSION)
                .putExtra(com.evmach.modbridge.features.companion.CompanionEntity.SYNCED_DATA_KEY,
                        com.evmach.modbridge.features.util.ProtoValues.integer(
                                com.evmach.modbridge.features.companion.CompanionEntity.SYNCED_DATA_VERSION))
                .build();
        helloAttempts++;
        helloSentAt = System.nanoTime();
        state = State.HELLO_SENT;
        if (send(minecraft, McRelay.newBuilder().setClientHello(hello).build())) {
            Log.info("relé: handshake enviado ao servidor (tentativa {}/{}, id do companheiro {})", helloAttempts,
                    HELLO_MAX_ATTEMPTS, hello.getCompanionTypeId());
        }
    }

    private static boolean send(Minecraft minecraft, McRelay message) {
        ClientPacketListener connection = minecraft.getConnection();
        if (connection == null) {
            return false;
        }
        byte[] bytes = message.toByteArray();
        if (bytes.length > RelayPayload.MAX_SERVERBOUND_BYTES) {
            Log.warnRateLimited("client-relay-big", 10_000L, "relé: mensagem {} com {} bytes não cabe no pacote; descartada",
                    message.getMsgCase(), bytes.length);
            return false;
        }
        try {
            connection.send(new ServerboundCustomPayloadPacket(new RelayPayload(bytes)));
            return true;
        } catch (RuntimeException e) {
            Log.warnRateLimited("client-relay-send", 10_000L, "relé: falha ao mandar {}: {}", message.getMsgCase(),
                    e.toString());
            return false;
        }
    }

    /** Encerra o relé (saiu do servidor): falha os pendentes, limpa o estado e volta às capacidades de cliente. */
    private static void end(GameLinkConnection link, String reason) {
        boolean wasActive = state == State.ACTIVE;
        for (Pending pending : PENDING.values()) {
            pending.link().reply(pending.received(), Results.unavailable("relé encerrado: " + reason).toBuilder()
                    .setRequestId(pending.received().command().getRequestId()).build());
        }
        PENDING.clear();
        EVENTS.clear();
        if (wasActive && link != null) {
            if (snapshotsSent && link.isConnected()) {
                // Snapshot completo e vazio: o bridge esquece as entidades vistas por este lado.
                link.sendSnapshot(TickSnapshot.newBuilder()
                        .setSeq(link.nextSnapshotSeq())
                        .setFull(true)
                        .setSide(Side.SIDE_CLIENT)
                        .build(), link.generation());
            }
        }
        state = State.IDLE;
        granted = List.of();
        groups = Set.of();
        owned = Set.of();
        snapshots = null;
        snapshotsSent = false;
        wantEventsSent = false;
        if (wasActive) {
            if (link != null) {
                link.updateCapabilities(Capabilities.client(), reason);
            }
            Log.info("relé encerrado ({}); link cliente volta às capacidades de cliente", reason);
        }
    }

    private static void expirePending() {
        if (PENDING.isEmpty()) {
            return;
        }
        long now = System.nanoTime();
        Iterator<Pending> it = PENDING.values().iterator();
        while (it.hasNext()) {
            if (now - it.next().deadlineNanos() > 0L) {
                it.remove(); // o bridge já respondeu DEADLINE_EXCEEDED ao host
            }
        }
    }

    private static List<Event> drainEvents(int max) {
        List<Event> out = new ArrayList<>(Math.min(max, EVENTS.size()));
        while (out.size() < max && !EVENTS.isEmpty()) {
            out.add(EVENTS.pollFirst());
        }
        return out;
    }

    private static void clearInbound() {
        while (INBOUND.poll() != null) {
            INBOUND_SIZE.decrementAndGet();
        }
        INBOUND_SIZE.set(0);
    }

    /** As capacidades mandadas pelo servidor; se vierem vazias, deriva dos grupos (mesmo mapeamento). */
    private static List<Capability> grantedCapabilities(List<Capability> fromServer, List<String> groupNames,
            String readScope) {
        if (!fromServer.isEmpty()) {
            return List.copyOf(fromServer);
        }
        return List.copyOf(RelayGroups.capabilities(groupNames, readScope));
    }

    private static List<String> names(List<Capability> caps) {
        List<String> out = new ArrayList<>(caps.size());
        for (Capability c : caps) {
            out.add(c.getName());
        }
        return out;
    }
}
