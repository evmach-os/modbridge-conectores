package com.evmach.modbridge.server;

import java.util.List;
import java.util.Map;

import com.evmach.modbridge.core.Capabilities;
import com.evmach.modbridge.core.Log;
import com.evmach.modbridge.core.ModBridgeCore;
import com.evmach.modbridge.core.Values;
import com.evmach.modbridge.features.Features;
import com.evmach.modbridge.link.GameLinkConnection;
import com.evmach.modbridge.link.StateMemory;
import com.evmach.modbridge.protocol.v1.CommandResult;
import com.evmach.modbridge.protocol.v1.Event;
import com.evmach.modbridge.protocol.v1.Side;
import com.evmach.modbridge.protocol.v1.TickSnapshot;
import com.evmach.modbridge.server.handlers.NpcHandlers;
import com.evmach.modbridge.server.handlers.PlayerHandlers;
import com.evmach.modbridge.server.handlers.WorldHandlers;
import com.evmach.modbridge.server.relay.RelayServer;

import net.minecraft.server.MinecraftServer;

/**
 * Lado servidor do shim ({@code SIDE_SERVER}): abre o link quando um MinecraftServer (integrado ou
 * dedicado) termina de iniciar, aplica comandos e manda snapshots a cada tick, e fecha o link
 * quando o servidor para. Chamado pelos hooks (mixins); não depende do loader.
 */
public final class ServerRuntime {
    private static final int MAX_COMMANDS_PER_TICK = 64;
    private static final long COMMAND_BUDGET_NANOS = 2_000_000L;
    private static final int MAX_EVENTS_PER_TICK = 1024;

    private static volatile MinecraftServer server;
    private static volatile GameLinkConnection link;
    private static SnapshotBuilder snapshots;
    private static int lastTickCount = Integer.MIN_VALUE;
    private static boolean defaultsRegistered;

    private ServerRuntime() {
    }

    /** Registra os handlers padrão do núcleo (não sobrescreve os da parte features). */
    public static synchronized void registerDefaultHandlers() {
        if (defaultsRegistered) {
            return;
        }
        defaultsRegistered = true;
        PlayerHandlers.register();
        WorldHandlers.register();
        NpcHandlers.register();
    }

    // ---------------------------------------------------------------- ciclo de vida

    /** O servidor terminou de iniciar (MinecraftServer#runServer, antes do laço de ticks). */
    public static synchronized void onServerStarted(MinecraftServer s) {
        if (server == s && link != null) {
            return;
        }
        if (link != null) {
            stopLink("outro servidor iniciou");
        }
        registerDefaultHandlers();
        server = s;
        snapshots = new SnapshotBuilder();
        lastTickCount = Integer.MIN_VALUE;
        boolean dedicated = s.isDedicatedServer();
        GameLinkConnection l = ModBridgeCore.newLink(Side.SIDE_SERVER, "server",
                () -> ModBridgeCore.hello(Side.SIDE_SERVER, Capabilities.server(),
                        Map.of("dedicated", Values.of(dedicated))));
        link = l;
        ModBridgeCore.registerLink(l);
        l.start();
        Log.info("servidor {} iniciado; link do lado servidor ativo", dedicated ? "dedicado" : "integrado");
        try {
            RelayServer.onServerStarted(s);
        } catch (RuntimeException | LinkageError e) {
            Log.error("falha ao iniciar o relé multiplayer: {}", e.toString());
        }
    }

    /** Fim de cada iteração do laço do servidor (também roda com o servidor integrado pausado). */
    public static void onServerTick(MinecraftServer s) {
        if (s != server) {
            if (server == null) {
                onServerStarted(s);
            } else {
                return;
            }
        }
        int tick = s.getTickCount();
        boolean ticked = tick != lastTickCount;
        lastTickCount = tick;

        GameLinkConnection l = link;
        if (l != null) {
            processCommands(s, l);
        }
        // Relé multiplayer: handshakes e comandos dos jogadores com o mod, config e permissões.
        safely("relay", () -> RelayServer.tick(s, ticked));

        if (ticked) {
            safely("npc-orders", () -> NpcOrders.tick(s));
            safely("animations", () -> Animations.tick(s));
            try {
                Features.onServerTick(s);
            } catch (RuntimeException | LinkageError e) {
                Log.errorRateLimited("features-tick", 10_000L, "Features.onServerTick falhou: {}", e.toString());
            }
        } else if (s.isPaused()) {
            // Integrado pausado (protocolo 1.7): as respostas adiadas do piloto automático saem mesmo assim.
            try {
                Features.onServerPausedTick(s);
            } catch (RuntimeException | LinkageError e) {
                Log.errorRateLimited("features-paused-tick", 10_000L, "Features.onServerPausedTick falhou: {}",
                        e.toString());
            }
        }
        EntityEvents.endOfTick();

        boolean linkUp = l != null && l.isConnected();
        boolean relayUp = RelayServer.wantsEvents();
        if (linkUp || relayUp) {
            if (ticked || ServerEvents.hasPending()) {
                List<Event> events = ServerEvents.drain(MAX_EVENTS_PER_TICK);
                if (linkUp) {
                    sendSnapshot(s, l, events);
                }
                if (relayUp && !events.isEmpty()) {
                    safely("relay-events", () -> RelayServer.distributeEvents(s, events));
                }
            } else if (linkUp) {
                STATE.confirm(StateMemory.nowUs()); // jogo pausado: nada muda
            }
        } else {
            STATE.close();
            ServerEvents.clear();
        }
    }

    /** O servidor está parando (MinecraftServer#stopServer). */
    public static synchronized void onServerStopping(MinecraftServer s) {
        if (server != null && s != server) {
            return;
        }
        stopLink("servidor parando");
        STATE.close();
        try {
            RelayServer.onServerStopped();
        } catch (RuntimeException | LinkageError e) {
            Log.error("falha ao parar o relé multiplayer: {}", e.toString());
        }
        server = null;
        snapshots = null;
        NpcOrders.clear();
        Animations.clear();
        EntityEvents.clear();
        ServerEvents.clear();
        try {
            Features.onServerStopped();
        } catch (RuntimeException | LinkageError e) {
            Log.error("Features.onServerStopped falhou: {}", e.toString());
        }
    }

    // ---------------------------------------------------------------- estado

    public static MinecraftServer server() {
        return server;
    }

    public static GameLinkConnection link() {
        return link;
    }

    public static boolean isLinkConnected() {
        GameLinkConnection l = link;
        return l != null && l.isConnected();
    }

    /**
     * true se alguém consome eventos do servidor: o link servidor conectado ou algum jogador com o mod
     * (relé multiplayer) que quer eventos. Sem consumidor, os eventos nem são montados.
     */
    public static boolean wantsEvents() {
        return isLinkConnected() || RelayServer.wantsEvents();
    }

    /** Sessão atual do link servidor ("" se desconectado). */
    public static String sessionId() {
        GameLinkConnection l = link;
        return l == null ? "" : l.sessionId();
    }

    // ---------------------------------------------------------------- internos

    private static void processCommands(MinecraftServer s, GameLinkConnection l) {
        long start = System.nanoTime();
        int count = 0;
        GameLinkConnection.Received received;
        while (count < MAX_COMMANDS_PER_TICK && (count == 0 || System.nanoTime() - start < COMMAND_BUDGET_NANOS)
                && (received = l.pollCommand()) != null) {
            count++;
            CommandResult result;
            if (received.isExpired(System.nanoTime())) {
                result = Results.timeout("comando expirou na fila antes do tick")
                        .toBuilder().setRequestId(received.command().getRequestId()).build();
            } else {
                // Protocolo 1.7: o handler pode adiar a resposta (caminho/varredura calculados em pedaços por tick);
                // ela sai depois, ainda no prazo do comando, por este replier.
                GameLinkConnection.Received rec = received;
                result = CommandContext.run(null,
                        later -> l.reply(rec, later.toBuilder().setRequestId(rec.command().getRequestId()).build()),
                        () -> ServerCommandRouter.dispatch(s, rec.command()));
                if (result == CommandContext.PENDING) {
                    continue;
                }
            }
            l.reply(received, result);
        }
    }

    /** Um por processo: o nome sai da instância, que não muda entre mundos. */
    private static final StateMemory STATE = new StateMemory(ModBridgeCore.instanceId(), Log::warn);
    private static long lastPublishUs;

    private static void sendSnapshot(MinecraftServer s, GameLinkConnection l, List<Event> events) {
        SnapshotBuilder builder = snapshots;
        if (builder == null) {
            return;
        }
        long startedUs = StateMemory.nowUs();
        long gen = l.generation();
        boolean full = l.takeResync();
        try {
            TickSnapshot.Builder snapshot = builder.build(s, full, events);
            if (snapshot == null) {
                STATE.confirm(startedUs);
                return;
            }
            // A publicação também roda na thread do jogo, mas só se sabe quanto custou depois: entra a do estado anterior.
            long builtUs = StateMemory.nowUs();
            TickSnapshot ready = snapshot.setSeq(l.nextSnapshotSeq()).setCapturedUs(startedUs)
                    .setCaptureCostUs((int) Math.max(0L, builtUs - startedUs + lastPublishUs)).build();
            if (l.sendSnapshot(ready, gen)) {
                STATE.apply(ready);
            } else {
                STATE.close();
            }
            lastPublishUs = StateMemory.nowUs() - builtUs;
        } catch (RuntimeException e) {
            l.requestResync();
            Log.errorRateLimited("snapshot", 10_000L, "falha montando o TickSnapshot: {}", e.toString());
        }
    }

    private static void stopLink(String reason) {
        GameLinkConnection l = link;
        link = null;
        if (l != null) {
            l.stop(reason);
            ModBridgeCore.unregisterLink(l);
        }
    }

    private static void safely(String key, Runnable action) {
        try {
            action.run();
        } catch (RuntimeException e) {
            Log.errorRateLimited(key, 10_000L, "erro no tick ({}): {}", key, e.toString());
        }
    }
}
