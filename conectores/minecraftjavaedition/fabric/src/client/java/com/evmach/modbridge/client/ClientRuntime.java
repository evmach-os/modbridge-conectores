package com.evmach.modbridge.client;

import com.evmach.modbridge.client.relay.ClientRelay;
import com.evmach.modbridge.core.Log;
import com.evmach.modbridge.core.ModBridgeCore;
import com.evmach.modbridge.core.Values;
import com.evmach.modbridge.features.client.autopilot.Autopilot;
import com.evmach.modbridge.link.GameLinkConnection;
import com.evmach.modbridge.protocol.v1.Command;
import com.evmach.modbridge.protocol.v1.CommandResult;
import com.evmach.modbridge.protocol.v1.Side;
import com.evmach.modbridge.server.Results;

import java.util.Map;

import net.minecraft.client.Minecraft;

/**
 * Lado cliente do shim ({@code SIDE_CLIENT}): abre o link quando há um LocalPlayer num mundo e
 * fecha ao sair (com tolerância para trocas de dimensão/carregamento), e aplica os comandos de
 * controle do protagonista na thread do cliente, a cada tick.
 *
 * <p>Fora do relé, o lado cliente não manda TickSnapshot: o estado do mundo vem do lado servidor.
 * Num servidor remoto com ModBridge (relé, CONTRACTS.md §13), o link cliente também declara as
 * capacidades concedidas pelo servidor, repassa os comandos de servidor ao mod do servidor e manda
 * snapshots montados a partir do {@code ClientLevel} ({@link ClientRelay}). O controle do próprio
 * personagem é sempre local e nunca passa por permissões.
 */
public final class ClientRuntime {
    private static final int MAX_COMMANDS_PER_TICK = 64;
    private static final long COMMAND_BUDGET_NANOS = 2_000_000L;
    /** Ticks fora de um mundo antes de fechar o link (evita reconectar a cada troca de dimensão). */
    private static final int LEAVE_GRACE_TICKS = 40;

    private static GameLinkConnection link;
    private static int ticksOutOfWorld;

    private ClientRuntime() {
    }

    public static void onClientTick(Minecraft minecraft) {
        boolean inWorld = minecraft.player != null && minecraft.level != null;
        if (inWorld) {
            ticksOutOfWorld = 0;
            if (link == null) {
                startLink(minecraft);
            }
        } else if (link != null && ++ticksOutOfWorld > LEAVE_GRACE_TICKS) {
            Autopilot.reset(minecraft, "left_world"); // antes do Goodbye: o fim ainda pode sair pelo link
            stopLink("saiu do mundo");
            PlayerController.reset(minecraft);
        }

        GameLinkConnection l = link;
        try {
            ClientRelay.tick(minecraft, l);
        } catch (RuntimeException | LinkageError e) {
            Log.errorRateLimited("client-relay-tick", 10_000L, "erro no relé do cliente: {}", e.toString());
        }
        if (l != null) {
            processCommands(minecraft, l, inWorld);
            try {
                ClientRelay.sendSnapshot(minecraft, l);
            } catch (RuntimeException | LinkageError e) {
                Log.errorRateLimited("client-relay-snapshot", 10_000L, "erro no snapshot do relé: {}", e.toString());
            }
        }
        PlayerController.onClientTick(minecraft);
        try {
            // Protocolo 1.7: piloto automático (depois do PlayerController: as teclas seguradas dele prevalecem).
            Autopilot.onClientTick(minecraft);
        } catch (RuntimeException | LinkageError e) {
            Log.errorRateLimited("client-autopilot-tick", 10_000L, "erro no piloto automático: {}", e.toString());
        }
    }

    public static GameLinkConnection link() {
        return link;
    }

    private static void startLink(Minecraft minecraft) {
        boolean integrated = minecraft.hasSingleplayerServer();
        // Capacidades lidas a cada conexão: as de cliente, mais as do relé se ele estiver ativo.
        GameLinkConnection l = ModBridgeCore.newLink(Side.SIDE_CLIENT, "client",
                () -> ModBridgeCore.hello(Side.SIDE_CLIENT, ClientRelay.currentCapabilities(),
                        Map.of("integrated_server", Values.of(integrated),
                                "relay", Values.of(ClientRelay.isActive()))));
        link = l;
        ModBridgeCore.registerLink(l);
        l.start();
        Log.info("entrou num mundo ({}); link do lado cliente ativo", integrated ? "singleplayer" : "multiplayer");
    }

    private static void stopLink(String reason) {
        GameLinkConnection l = link;
        link = null;
        ticksOutOfWorld = 0;
        // Antes do Goodbye: um look ainda girando responde UNAVAILABLE pelo link que o trouxe.
        PlayerController.abortLook("link do lado cliente parado: " + reason);
        if (l != null) {
            l.stop(reason);
            ModBridgeCore.unregisterLink(l);
        }
    }

    private static void processCommands(Minecraft minecraft, GameLinkConnection l, boolean inWorld) {
        long start = System.nanoTime();
        int count = 0;
        GameLinkConnection.Received received;
        while (count < MAX_COMMANDS_PER_TICK && (count == 0 || System.nanoTime() - start < COMMAND_BUDGET_NANOS)
                && (received = l.pollCommand()) != null) {
            count++;
            CommandResult result;
            if (received.isExpired(System.nanoTime())) {
                result = Results.timeout("comando expirou na fila antes do tick");
            } else if (!inWorld) {
                result = Results.unavailable("o cliente não está num mundo");
            } else if (received.command().getOpCase() == Command.OpCase.COOP) {
                // Protocolo 1.11: o Minecraft não tem co-op por aqui (nem declara as capacidades).
                result = Results.unsupported("co-op não suportado no Minecraft");
            } else if (Autopilot.isClientTask(received.command())) {
                // Protocolo 1.7: ações do piloto automático do lado cliente (walk, mine_block, place, eat, collect,
                // stop); path/craft/smelt/scan são do servidor e caem no relé abaixo.
                try {
                    result = Autopilot.handle(minecraft, l, received);
                } catch (RuntimeException | LinkageError e) {
                    Log.errorRateLimited("client-autopilot", 10_000L, "erro no piloto automático: {}", e.toString());
                    result = Results.failure("erro no piloto automático: " + e);
                }
                if (result == null) {
                    continue; // place responde no fim; stop no relé: o servidor responde
                }
            } else if (ClientRelay.isClientOp(received.command().getOpCase())) {
                // O próprio personagem: sempre local, nunca bloqueado por permissões do servidor.
                try {
                    result = PlayerController.handle(minecraft, l, received);
                } catch (RuntimeException | LinkageError e) {
                    // Responde mesmo assim: o host não fica esperando até o timeout.
                    Log.errorRateLimited("client-command", 10_000L, "erro aplicando {} no cliente: {}",
                            received.command().getOpCase(), e.toString());
                    result = Results.failure("erro no lado cliente: " + e);
                }
                if (result == null) {
                    continue; // look com giro suave: responde quando a mira termina (AimAnimation)
                }
            } else {
                // Operação de servidor: só existe aqui pelo relé (servidor remoto com ModBridge).
                result = ClientRelay.forward(minecraft, l, received);
                if (result == null) {
                    continue; // repassada; o resultado chega do servidor com o request_id original
                }
            }
            l.reply(received, result.toBuilder().setRequestId(received.command().getRequestId()).build());
        }
    }
}
