package com.evmach.modbridge.server.relay;

import java.nio.file.Path;
import java.nio.file.attribute.FileTime;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.Iterator;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.Set;
import java.util.UUID;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.ConcurrentLinkedQueue;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicInteger;

import com.evmach.modbridge.core.Log;
import com.evmach.modbridge.core.ModBridgeCore;
import com.evmach.modbridge.protocol.v1.Command;
import com.evmach.modbridge.protocol.v1.CommandResult;
import com.evmach.modbridge.protocol.v1.Event;
import com.evmach.modbridge.protocol.v1.McClientHello;
import com.evmach.modbridge.protocol.v1.McOwnedEntities;
import com.evmach.modbridge.protocol.v1.McPermissionsChanged;
import com.evmach.modbridge.protocol.v1.McRelay;
import com.evmach.modbridge.protocol.v1.McRelayCommand;
import com.evmach.modbridge.protocol.v1.McRelayLimits;
import com.evmach.modbridge.protocol.v1.McRelayResult;
import com.evmach.modbridge.protocol.v1.McServerHelloAck;
import com.evmach.modbridge.protocol.v1.ProtocolVersion;
import com.evmach.modbridge.protocol.v1.Value;
import com.evmach.modbridge.relay.RelayGroups;
import com.evmach.modbridge.relay.RelayPayload;
import com.evmach.modbridge.relay.RelayProtos;
import com.evmach.modbridge.server.CommandContext;
import com.evmach.modbridge.server.EntityMapper;
import com.evmach.modbridge.server.Results;
import com.evmach.modbridge.server.Worlds;
import com.google.protobuf.InvalidProtocolBufferException;

import net.minecraft.network.chat.Component;
import net.minecraft.network.protocol.common.ClientboundCustomPayloadPacket;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.world.entity.Entity;

/**
 * Lado servidor do relé multiplayer (CONTRACTS.md §13): handshake dos clientes com o mod, permissões
 * ({@code config/modbridge-server.json}), execução dos comandos repassados (na thread do servidor,
 * durante o tick), eventos filtrados por jogador e companheiros ocultos para clientes sem o mod.
 *
 * <p>O link servidor do próprio servidor (o {@code ModBridge.exe} do dono) não passa por aqui: continua
 * com acesso total.
 */
public final class RelayServer {
    private static final int MAX_INBOUND = 4096;
    private static final int MAX_INBOUND_PER_TICK = 128;
    private static final long INBOUND_BUDGET_NANOS = 3_000_000L;
    private static final long DEFAULT_COMMAND_TIMEOUT_MS = 2000L;
    /** Checagem do arquivo de config (~5 s). */
    private static final int CONFIG_CHECK_TICKS = 100;
    /** Reavaliação de permissões (op/deop) e entidades próprias (~1 s). */
    private static final int PERIODIC_TICKS = 20;
    private static final int MAX_OWNED_IDS = 10_000;

    private record Inbound(ServerPlayer player, byte[] data, long receivedNanos) {
    }

    private static final ConcurrentLinkedQueue<Inbound> INBOUND = new ConcurrentLinkedQueue<>();
    private static final AtomicInteger INBOUND_SIZE = new AtomicInteger();
    private static final Map<UUID, RelaySession> SESSIONS = new ConcurrentHashMap<>();
    /** Jogadores já avisados (log/chat do dono) por estarem sem handshake; só na thread do servidor. */
    private static final Set<UUID> WARNED_NO_HANDSHAKE = new java.util.HashSet<>();
    /** 20 s depois de entrar (o cliente tenta o handshake 3 vezes, de 5 em 5 s). */
    private static final int NO_HANDSHAKE_WARN_TICKS = 400;

    private static volatile MinecraftServer server;
    private static volatile RelayConfig config = RelayConfig.defaults();
    private static volatile boolean configLoaded;
    private static volatile boolean wantEvents;
    private static volatile boolean ownedDirty;
    private static Path configPath;
    private static FileTime configMtime;
    private static boolean permissionsDirty;
    private static String permissionsReason = "";
    private static long tickCounter;

    private RelayServer() {
    }

    // ---------------------------------------------------------------- ciclo de vida

    /** Servidor iniciou. Dedicado: carrega/cria a config já; integrado: só quando um convidado LAN chegar. */
    public static synchronized void onServerStarted(MinecraftServer s) {
        clearState();
        server = s;
        configPath = RelayConfig.path(s);
        if (s.isDedicatedServer()) {
            ensureConfig();
            Log.info("relé multiplayer ativo (canal {}); permissões em {}", RelayPayload.ID, configPath.toAbsolutePath());
        }
    }

    public static synchronized void onServerStopped() {
        clearState();
        server = null;
    }

    private static void clearState() {
        SESSIONS.clear();
        VoiceRelay.clear();
        WARNED_NO_HANDSHAKE.clear();
        while (INBOUND.poll() != null) {
            INBOUND_SIZE.decrementAndGet();
        }
        INBOUND_SIZE.set(0);
        config = RelayConfig.defaults();
        configLoaded = false;
        configMtime = null;
        wantEvents = false;
        ownedDirty = false;
        permissionsDirty = false;
        tickCounter = 0L;
    }

    private static RelayConfig ensureConfig() {
        if (!configLoaded && configPath != null) {
            config = RelayConfig.loadOrCreate(configPath, RelayConfig.defaults());
            configMtime = RelayConfig.modifiedTime(configPath);
            configLoaded = true;
            Log.info("config do relé carregada: {}", describe(config));
        }
        return config;
    }

    // ---------------------------------------------------------------- consultas (qualquer thread)

    /** true se algum jogador com o mod quer eventos (o link dele com o bridge está conectado). */
    public static boolean wantsEvents() {
        return wantEvents;
    }

    public static boolean hasSessions() {
        return !SESSIONS.isEmpty();
    }

    public static int sessionCount() {
        return SESSIONS.size();
    }

    /**
     * O companheiro pode ser mandado a este jogador? Só a quem completou o handshake com o mesmo id
     * numérico de {@code modbridge:companion} (CONTRACTS.md §13.3); o dono do mundo integrado sempre.
     * Chamado pelo rastreamento de entidades ({@code Entity#broadcastToPlayer}), na thread do servidor.
     */
    public static boolean companionVisibleTo(ServerPlayer player) {
        if (!config.hideCompanionFromVanillaClients) {
            return true;
        }
        MinecraftServer s = player.level().getServer();
        if (s != null && !s.isDedicatedServer() && s.isSingleplayerOwner(player.nameAndId())) {
            return true;
        }
        RelaySession session = SESSIONS.get(player.getUUID());
        return session != null && session.connection == player.connection && session.companionIdMatch;
    }

    /** Protocolo 1.10: o cliente deste jogador toca a voz das companheiras (o dono do mundo integrado não faz handshake). */
    static boolean playsVoice(ServerPlayer player) {
        MinecraftServer s = player.level().getServer();
        if (s != null && !s.isDedicatedServer() && s.isSingleplayerOwner(player.nameAndId())) {
            return VoiceRelay.localClientReady;
        }
        RelaySession session = SESSIONS.get(player.getUUID());
        return session != null && session.connection == player.connection && session.companionIdMatch && session.voice;
    }

    public static void markOwnedDirty() {
        ownedDirty = true;
    }

    // ---------------------------------------------------------------- entrada (thread de rede)

    /** Payload {@code modbridge:link} recebido de um jogador. Seguro em qualquer thread; só enfileira. */
    public static void enqueueInbound(ServerPlayer player, byte[] data) {
        if (player == null || data == null || server == null) {
            return;
        }
        if (data.length > RelayPayload.MAX_SERVERBOUND_BYTES) {
            Log.warnRateLimited("relay-inbound-big", 10_000L, "relé: payload de {} com {} bytes descartado (máx. {})",
                    player.getName().getString(), data.length, RelayPayload.MAX_SERVERBOUND_BYTES);
            return;
        }
        if (INBOUND_SIZE.get() >= MAX_INBOUND) {
            Log.warnRateLimited("relay-inbound-full", 10_000L, "relé: fila de entrada cheia; payload descartado");
            return;
        }
        INBOUND.add(new Inbound(player, data, System.nanoTime()));
        INBOUND_SIZE.incrementAndGet();
    }

    // ---------------------------------------------------------------- tick (thread do servidor)

    /** Fim de cada iteração do laço do servidor: handshakes, comandos, config, permissões e donos. */
    public static void tick(MinecraftServer s, boolean ticked) {
        if (s != server) {
            return;
        }
        processInbound(s);
        if (ticked && s.getTickCount() % 20 == 0) {
            warnPlayersWithoutHandshake(s);
        }
        if (SESSIONS.isEmpty() && !configLoaded) {
            return;
        }
        pruneSessions(s);
        if (!ticked) {
            return;
        }
        tickCounter++;
        if (configLoaded && tickCounter % CONFIG_CHECK_TICKS == 0L) {
            checkConfigFile(s);
        }
        if (SESSIONS.isEmpty()) {
            return;
        }
        if (permissionsDirty || tickCounter % PERIODIC_TICKS == 0L) {
            refreshPermissions(s, permissionsDirty ? permissionsReason : "permissões reavaliadas (op/config)");
            permissionsDirty = false;
        }
        if (ownedDirty || tickCounter % PERIODIC_TICKS == 0L) {
            ownedDirty = false;
            refreshOwned(s);
        }
    }

    /**
     * Jogador há mais de 20 s no servidor sem concluir o handshake: sem o mod, ou o relé dele não respondeu — os
     * companheiros ficam ocultos para ele. Avisa uma vez por jogador: no log e, num mundo aberto em LAN, também no
     * chat do dono do mundo (quem vê o parceiro e não entende por que o amigo não vê).
     */
    private static void warnPlayersWithoutHandshake(MinecraftServer s) {
        WARNED_NO_HANDSHAKE.removeIf(id -> s.getPlayerList().getPlayer(id) == null);
        for (ServerPlayer player : s.getPlayerList().getPlayers()) {
            UUID id = player.getUUID();
            if (player.tickCount < NO_HANDSHAKE_WARN_TICKS || SESSIONS.containsKey(id) || WARNED_NO_HANDSHAKE.contains(id)
                    || (!s.isDedicatedServer() && s.isSingleplayerOwner(player.nameAndId()))) {
                continue;
            }
            WARNED_NO_HANDSHAKE.add(id);
            String name = player.getName().getString();
            Log.info("relé: {} está no servidor sem o handshake do ModBridge (sem o mod, ou o relé dele não respondeu); "
                    + "os companheiros ficam ocultos para ele", name);
            if (!s.isDedicatedServer()) {
                for (ServerPlayer owner : s.getPlayerList().getPlayers()) {
                    if (s.isSingleplayerOwner(owner.nameAndId())) {
                        owner.sendSystemMessage(Component.literal("[ModBridge] " + name + " entrou sem o ModBridge (ou o "
                                + "relé dele não respondeu): os parceiros ficam ocultos para " + name + ". Confira se o "
                                + "mod do ModBridge está na pasta mods dele, na mesma versão do seu.")
                                .withStyle(net.minecraft.ChatFormatting.GRAY));
                    }
                }
            }
        }
    }

    private static void processInbound(MinecraftServer s) {
        long start = System.nanoTime();
        int count = 0;
        Inbound in;
        while (count < MAX_INBOUND_PER_TICK && (count == 0 || System.nanoTime() - start < INBOUND_BUDGET_NANOS)
                && (in = INBOUND.poll()) != null) {
            INBOUND_SIZE.decrementAndGet();
            count++;
            // Resolve para o ServerPlayer atual (o respawn cria outro objeto, com a mesma conexão).
            ServerPlayer player = s.getPlayerList().getPlayer(in.player().getUUID());
            if (player == null || player.connection != in.player().connection || player.hasDisconnected()) {
                continue;
            }
            McRelay msg;
            try {
                msg = McRelay.parseFrom(in.data());
            } catch (InvalidProtocolBufferException e) {
                Log.warnRateLimited("relay-parse", 10_000L, "relé: payload inválido de {}: {}",
                        player.getName().getString(), e.getMessage());
                continue;
            }
            try {
                switch (msg.getMsgCase()) {
                    case CLIENT_HELLO -> onHello(s, player, msg.getClientHello());
                    case RELAY_COMMAND -> onCommand(s, player, msg.getRelayCommand(), in.receivedNanos());
                    case CLIENT_STATE -> {
                        RelaySession session = sessionOf(player);
                        if (session != null) {
                            session.wantEvents = msg.getClientState().getWantEvents();
                            session.voice = msg.getClientState().getVoice();
                            updateWantEvents();
                        }
                    }
                    default -> Log.debug("relé: mensagem {} de {} ignorada", msg.getMsgCase(), player.getName().getString());
                }
            } catch (RuntimeException e) {
                Log.errorRateLimited("relay-handle", 10_000L, "relé: erro tratando {} de {}: {}", msg.getMsgCase(),
                        player.getName().getString(), e.toString());
            }
        }
    }

    private static RelaySession sessionOf(ServerPlayer player) {
        RelaySession session = SESSIONS.get(player.getUUID());
        if (session == null || session.connection != player.connection) {
            return null;
        }
        if (session.player != player) {
            session.player = player;
        }
        return session;
    }

    // ---------------------------------------------------------------- handshake

    private static void onHello(MinecraftServer s, ServerPlayer player, McClientHello hello) {
        RelayConfig cfg = ensureConfig();
        int major = hello.getProtocolVersion().getMajor();
        if (major != ModBridgeCore.PROTOCOL_MAJOR) {
            String reason = "protocolo " + major + "." + hello.getProtocolVersion().getMinor()
                    + " incompatível com o servidor (" + ModBridgeCore.PROTOCOL_MAJOR + "." + ModBridgeCore.PROTOCOL_MINOR + ")";
            send(player, McRelay.newBuilder().setServerHelloAck(McServerHelloAck.newBuilder()
                    .setAccepted(false)
                    .setReason(reason)
                    .setProtocolVersion(protocolVersion())
                    .setModVersion(ModBridgeCore.SHIM_VERSION)).build());
            Log.warn("relé: handshake de {} recusado: {}", player.getName().getString(), reason);
            return;
        }
        int serverCompanionId = RelayPayload.companionTypeId();
        boolean match = serverCompanionId < 0 || hello.getCompanionTypeId() == serverCompanionId;
        // id igual, mas o mod do cliente é anterior aos dados sincronizados do companheiro deste servidor
        boolean outdated = false;
        if (match && serverCompanionId >= 0 && hello.getProtocolVersion().getMinor() < 6) {
            // Protocolo 1.6: o companheiro ganhou dados sincronizados novos (expressão, antena, energia); um mod
            // anterior não os conhece e cairia ao recebê-los. Para ele o companheiro fica oculto (como id diferente).
            Log.warn("relé: {} usa o protocolo {}.{}; o companheiro (dados do 1.6) não será mandado a ele",
                    player.getName().getString(), major, hello.getProtocolVersion().getMinor());
            match = false;
            outdated = true;
        }
        int dataVersion = companionDataVersion(hello);
        if (match && serverCompanionId >= 0
                && dataVersion < com.evmach.modbridge.features.companion.CompanionEntity.SYNCED_DATA_VERSION) {
            // Cor do corpo (CompanionExpression.skin, ainda 1.6): mais um dado sincronizado (DATA_SKIN). Um mod 1.6
            // anterior não o conhece e cairia ao recebê-lo: para ele o companheiro fica oculto (como id diferente).
            Log.warn("relé: {} tem o mod {} (dados do companheiro v{} < v{}); o companheiro não será mandado a ele",
                    player.getName().getString(), hello.getModVersion(), dataVersion,
                    com.evmach.modbridge.features.companion.CompanionEntity.SYNCED_DATA_VERSION);
            match = false;
            outdated = true;
        }
        Set<String> groups = cfg.evaluate(s, player);
        RelaySession session = new RelaySession(player, hello.getModVersion(), match, groups, hello.getWantEvents());
        session.voice = hello.getVoice();
        session.lastPermissionKey = permissionKey(cfg, groups);
        RelaySession previous = SESSIONS.put(session.playerId, session);
        updateWantEvents();
        ownedDirty = true;

        send(player, McRelay.newBuilder().setServerHelloAck(McServerHelloAck.newBuilder()
                .setAccepted(true)
                .setProtocolVersion(protocolVersion())
                .setModVersion(ModBridgeCore.SHIM_VERSION)
                .addAllGroups(groups)
                .addAllCapabilities(RelayGroups.capabilities(groups, cfg.readScope))
                .setLimits(limits(cfg, groups))
                .setCompanionIdMatch(match)
                .setReadScope(cfg.readAll(groups) ? RelayConfig.SCOPE_ALL : RelayConfig.SCOPE_TRACKED)
                .setPolicy(cfg.policy)
                .setPlayerId(session.playerId.toString())).build());

        Log.info("relé: handshake de {} concluído{} (mod {}, companheiro {}); grupos concedidos: {}", session,
                previous != null ? " (refeito)" : "", hello.getModVersion(),
                match ? "ok" : "id diferente (" + hello.getCompanionTypeId() + " != " + serverCompanionId + ")", groups);
        if (outdated) {
            player.sendSystemMessage(Component.literal("[ModBridge] O seu mod (" + hello.getModVersion() + ") é anterior ao do "
                    + "servidor (" + ModBridgeCore.SHIM_VERSION + "). Os companheiros ficam ocultos para você até atualizar."));
        } else if (!match) {
            Log.warn("relé: {} tem outro id numérico para modbridge:companion; o companheiro não será mandado a ele",
                    session);
            player.sendSystemMessage(Component.literal("[ModBridge] O seu cliente registrou modbridge:companion com "
                    + "outro id numérico (outro conjunto de mods?). Os companheiros ficam ocultos para você neste servidor."));
        }
        try {
            // Pareia os companheiros que estavam ocultos enquanto o cliente era tratado como "sem mod".
            Tracking.resync(player);
        } catch (RuntimeException e) {
            Log.warn("relé: falha ao reavaliar o rastreamento de {}: {}", session, e.toString());
        }
    }

    /**
     * Dados sincronizados do companheiro que o cliente conhece ({@code extra["companion_data"]}); sem a chave = 1 (um
     * mod 1.6 de antes da cor do corpo).
     */
    private static int companionDataVersion(McClientHello hello) {
        Value v = hello.getExtraMap().get(com.evmach.modbridge.features.companion.CompanionEntity.SYNCED_DATA_KEY);
        if (v == null) {
            return 1;
        }
        return switch (v.getKindCase()) {
            case INT_VALUE -> (int) Math.min(Integer.MAX_VALUE, Math.max(0L, v.getIntValue()));
            case DOUBLE_VALUE -> (int) v.getDoubleValue();
            default -> 1;
        };
    }

    // ---------------------------------------------------------------- comandos

    private static void onCommand(MinecraftServer s, ServerPlayer player, McRelayCommand rc, long receivedNanos) {
        Command command = rc.getCommand();
        RelaySession session = sessionOf(player);
        CommandResult result;
        if (session == null) {
            result = Results.unavailable("handshake do relé não concluído");
        } else {
            long timeoutMs = command.getTimeoutMs() > 0L ? command.getTimeoutMs() : DEFAULT_COMMAND_TIMEOUT_MS;
            if (System.nanoTime() - receivedNanos > TimeUnit.MILLISECONDS.toNanos(timeoutMs)) {
                result = Results.timeout("comando do relé expirou na fila antes do tick");
            } else {
                try {
                    // Protocolo 1.7: o handler pode adiar a resposta (caminho/varredura em pedaços por tick); ela
                    // sai depois, no prazo do comando, para o jogador atual da sessão (sobrevive ao respawn).
                    RelaySession current = session;
                    result = CommandContext.run(null,
                            later -> sendResult(current.player != null ? current.player : player, rc, command, later),
                            () -> RelayGuard.execute(s, current, config, command));
                } catch (RuntimeException | LinkageError e) {
                    Log.warn("relé: erro aplicando {} de {}: {}", command.getOpCase(), session, e.toString());
                    result = Results.failure(e.toString());
                }
                if (result == CommandContext.PENDING) {
                    return;
                }
            }
        }
        sendResult(player, rc, command, result);
    }

    /** Manda o resultado de um comando do relé ao jogador (cortado para caber no pacote). */
    private static void sendResult(ServerPlayer player, McRelayCommand rc, Command command, CommandResult result) {
        CommandResult fitted = RelayProtos.fit(result.toBuilder().setRequestId(command.getRequestId()).build(),
                RelayPayload.MAX_CLIENTBOUND_BYTES);
        send(player, McRelay.newBuilder()
                .setRelayResult(McRelayResult.newBuilder().setRelayId(rc.getRelayId()).setResult(fitted))
                .build());
    }

    // ---------------------------------------------------------------- eventos

    /**
     * Repassa os eventos do tick a cada jogador com o mod que quer eventos, filtrados pelo escopo
     * (CONTRACTS.md §13.5), em um ou mais {@code McRelayEvents}.
     */
    public static void distributeEvents(MinecraftServer s, List<Event> events) {
        if (s != server || events.isEmpty() || !wantEvents || SESSIONS.isEmpty()) {
            return;
        }
        Map<String, Entity> lookups = new HashMap<>();
        RelayConfig cfg = config;
        for (RelaySession session : SESSIONS.values()) {
            if (!session.wantEvents) {
                continue;
            }
            ServerPlayer player = session.player;
            if (player == null || player.hasDisconnected()) {
                continue;
            }
            boolean readAll = cfg.readAll(session.groups);
            List<Event> out = new ArrayList<>();
            for (Event e : events) {
                try {
                    if (eventVisible(s, session, player, readAll, e, lookups)) {
                        out.add(e);
                    }
                } catch (RuntimeException ex) {
                    Log.errorRateLimited("relay-event-filter", 10_000L, "relé: erro filtrando {}: {}", e.getType(),
                            ex.toString());
                }
            }
            if (!out.isEmpty()) {
                for (McRelay batch : RelayProtos.eventBatches(out, RelayPayload.MAX_CLIENTBOUND_BYTES)) {
                    send(player, batch);
                }
            }
        }
    }

    private static boolean eventVisible(MinecraftServer s, RelaySession session, ServerPlayer player, boolean readAll,
            Event e, Map<String, Entity> lookups) {
        String type = e.getType();
        if ("player.chat".equals(type)) {
            return true; // como o chat normal
        }
        if (readAll) {
            return true;
        }
        String me = session.playerId.toString();
        String sourceId = e.hasSource() ? e.getSource().getId() : "";
        String targetId = e.hasTarget() ? e.getTarget().getId() : "";
        if (type.startsWith("player.task_")) {
            // Protocolo 1.7: andamento/fim das tarefas do piloto automático só para o próprio jogador.
            return me.equals(sourceId);
        }
        if (type.startsWith("companion.")) {
            return ownedCompanion(s, sourceId, session.playerId, lookups)
                    || ownedCompanion(s, targetId, session.playerId, lookups);
        }
        if ("perception.changed".equals(type)) {
            return me.equals(sourceId) || Ownership.isOwnedBy(lookup(s, sourceId, lookups), session.playerId);
        }
        if ("sound.played".equals(type)) {
            return hears(player, e);
        }
        // entity.* e demais: da própria entidade, de uma entidade dele ou rastreada por ele.
        if (me.equals(sourceId) || me.equals(targetId)) {
            return true;
        }
        Entity source = lookup(s, sourceId, lookups);
        return source != null && (Ownership.isOwnedBy(source, session.playerId) || Tracking.isTrackedBy(source, player));
    }

    private static boolean ownedCompanion(MinecraftServer s, String id, UUID player, Map<String, Entity> lookups) {
        Entity e = lookup(s, id, lookups);
        return e != null && EntityMapper.isCompanion(e) && Ownership.isOwnedBy(e, player);
    }

    /** sound.played: no mesmo mundo e dentro do alcance em que o vanilla manda o som (16 m × volume, mín. 16). */
    private static boolean hears(ServerPlayer player, Event e) {
        Map<String, Value> data = e.getDataMap();
        Value world = data.get("world");
        if (world != null && !world.getStringValue().isEmpty()
                && !world.getStringValue().equals(Worlds.id(player.level()))) {
            return false;
        }
        Value pos = data.get("position");
        if (pos == null || !pos.hasVec3Value()) {
            return false;
        }
        Value volumeValue = data.get("volume");
        double volume = volumeValue == null ? 1.0 : volumeValue.getDoubleValue();
        double range = Math.max(16.0, 16.0 * volume);
        com.evmach.modbridge.protocol.v1.Vec3 p = pos.getVec3Value();
        return player.position().distanceToSqr(p.getX(), p.getY(), p.getZ()) <= range * range;
    }

    private static Entity lookup(MinecraftServer s, String id, Map<String, Entity> lookups) {
        if (id == null || id.isEmpty()) {
            return null;
        }
        if (lookups.containsKey(id)) {
            return lookups.get(id);
        }
        Entity e = EntityMapper.find(s, id);
        lookups.put(id, e);
        return e;
    }

    // ---------------------------------------------------------------- manutenção periódica

    private static void pruneSessions(MinecraftServer s) {
        boolean changed = false;
        Iterator<RelaySession> it = SESSIONS.values().iterator();
        while (it.hasNext()) {
            RelaySession session = it.next();
            ServerPlayer current = s.getPlayerList().getPlayer(session.playerId);
            if (current == null || current.connection != session.connection || current.hasDisconnected()) {
                it.remove();
                changed = true;
                Log.info("relé: {} saiu (sessão do relé encerrada)", session);
                continue;
            }
            if (current != session.player) {
                session.player = current; // respawn: novo ServerPlayer, mesma conexão
            }
        }
        if (changed) {
            updateWantEvents();
        }
    }

    private static void checkConfigFile(MinecraftServer s) {
        if (configPath == null) {
            return;
        }
        FileTime now = RelayConfig.modifiedTime(configPath);
        if (Objects.equals(now, configMtime)) {
            return;
        }
        RelayConfig old = config;
        config = RelayConfig.loadOrCreate(configPath, old);
        configMtime = RelayConfig.modifiedTime(configPath);
        Log.info("config do relé recarregada de {}: {}", configPath.toAbsolutePath(), describe(config));
        permissionsDirty = true;
        permissionsReason = "config do servidor recarregada";
        if (old.hideCompanionFromVanillaClients != config.hideCompanionFromVanillaClients) {
            // Reavalia quem recebe companheiros (pareia ou remove conforme a nova regra).
            for (ServerPlayer player : s.getPlayerList().getPlayers()) {
                try {
                    Tracking.resync(player);
                } catch (RuntimeException e) {
                    Log.debug("relé: falha ao reavaliar o rastreamento de {}: {}", player.getName().getString(), e.toString());
                }
            }
        }
    }

    private static void refreshPermissions(MinecraftServer s, String reason) {
        RelayConfig cfg = config;
        for (RelaySession session : SESSIONS.values()) {
            ServerPlayer player = session.player;
            Set<String> groups = cfg.evaluate(s, player);
            String key = permissionKey(cfg, groups);
            if (key.equals(session.lastPermissionKey)) {
                continue;
            }
            session.groups = groups;
            session.lastPermissionKey = key;
            send(player, McRelay.newBuilder().setPermissionsChanged(McPermissionsChanged.newBuilder()
                    .addAllGroups(groups)
                    .addAllCapabilities(RelayGroups.capabilities(groups, cfg.readScope))
                    .setLimits(limits(cfg, groups))
                    .setReason(reason)
                    .setReadScope(cfg.readAll(groups) ? RelayConfig.SCOPE_ALL : RelayConfig.SCOPE_TRACKED)).build());
            Log.info("relé: permissões de {} mudaram ({}): grupos concedidos: {}", session, reason, groups);
        }
    }

    private static void refreshOwned(MinecraftServer s) {
        Map<UUID, Set<String>> all = Ownership.ownedByAll(s);
        for (RelaySession session : SESSIONS.values()) {
            Set<String> now = all.getOrDefault(session.playerId, Set.of());
            if (now.equals(session.lastOwned)) {
                continue;
            }
            session.lastOwned = Set.copyOf(now);
            McOwnedEntities.Builder owned = McOwnedEntities.newBuilder();
            int n = 0;
            for (String id : now) {
                if (++n > MAX_OWNED_IDS) {
                    break;
                }
                owned.addIds(id);
            }
            send(session.player, McRelay.newBuilder().setOwnedEntities(owned).build());
        }
    }

    private static void updateWantEvents() {
        boolean any = false;
        for (RelaySession session : SESSIONS.values()) {
            if (session.wantEvents) {
                any = true;
                break;
            }
        }
        wantEvents = any;
    }

    // ---------------------------------------------------------------- utilitários

    static void send(ServerPlayer player, McRelay message) {
        if (player == null || player.hasDisconnected()) {
            return;
        }
        byte[] bytes = message.toByteArray();
        if (bytes.length > RelayPayload.MAX_CLIENTBOUND_BYTES) {
            Log.warnRateLimited("relay-send-big", 10_000L, "relé: mensagem {} com {} bytes não cabe no pacote; descartada",
                    message.getMsgCase(), bytes.length);
            return;
        }
        try {
            player.connection.send(new ClientboundCustomPayloadPacket(new RelayPayload(bytes)));
        } catch (RuntimeException e) {
            Log.warnRateLimited("relay-send", 10_000L, "relé: falha ao mandar {} para {}: {}", message.getMsgCase(),
                    player.getName().getString(), e.toString());
        }
    }

    private static ProtocolVersion protocolVersion() {
        return ProtocolVersion.newBuilder()
                .setMajor(ModBridgeCore.PROTOCOL_MAJOR)
                .setMinor(ModBridgeCore.PROTOCOL_MINOR)
                .build();
    }

    /** Limites do jogador; quem tem o grupo {@code world} não tem limite (-1). */
    private static McRelayLimits limits(RelayConfig cfg, Set<String> groups) {
        boolean unlimited = groups.contains(RelayGroups.WORLD);
        return McRelayLimits.newBuilder()
                .setMaxCompanions(unlimited ? -1 : cfg.maxCompanionsPerPlayer)
                .setMaxNpcs(unlimited ? -1 : cfg.maxNpcsPerPlayer)
                .setMaxServerboundBytes(RelayPayload.MAX_SERVERBOUND_BYTES)
                .build();
    }

    private static String permissionKey(RelayConfig cfg, Set<String> groups) {
        boolean unlimited = groups.contains(RelayGroups.WORLD);
        return String.join(",", groups) + "|" + cfg.readAll(groups) + "|"
                + (unlimited ? -1 : cfg.maxCompanionsPerPlayer) + "|" + (unlimited ? -1 : cfg.maxNpcsPerPlayer);
    }

    private static String describe(RelayConfig cfg) {
        return "policy " + cfg.policy + ", opLevelForGlobal " + cfg.opLevelForGlobal + ", readScope " + cfg.readScope
                + ", maxCompanionsPerPlayer " + cfg.maxCompanionsPerPlayer + ", maxNpcsPerPlayer " + cfg.maxNpcsPerPlayer
                + ", hideCompanionFromVanillaClients " + cfg.hideCompanionFromVanillaClients
                + ", grant " + cfg.grant.keySet() + ", deny " + cfg.deny.keySet();
    }
}
