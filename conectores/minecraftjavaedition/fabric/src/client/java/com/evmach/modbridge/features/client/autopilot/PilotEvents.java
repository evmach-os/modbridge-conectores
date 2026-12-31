package com.evmach.modbridge.features.client.autopilot;

import java.util.ArrayDeque;
import java.util.Map;

import com.evmach.modbridge.client.ClientRuntime;
import com.evmach.modbridge.client.relay.ClientRelay;
import com.evmach.modbridge.core.Log;
import com.evmach.modbridge.core.ModBridgeCore;
import com.evmach.modbridge.link.GameLinkConnection;
import com.evmach.modbridge.protocol.v1.EntityRef;
import com.evmach.modbridge.protocol.v1.Event;
import com.evmach.modbridge.protocol.v1.Side;
import com.evmach.modbridge.protocol.v1.TickSnapshot;
import com.evmach.modbridge.protocol.v1.Value;
import com.evmach.modbridge.server.Worlds;

import net.minecraft.client.Minecraft;
import net.minecraft.client.player.LocalPlayer;

/**
 * Eventos {@code player.task_progress} e {@code player.task_finished} (protocolo 1.7) pelo link do lado cliente.
 * Fora do relé o lado cliente não manda TickSnapshot, então os eventos vão num snapshot só com eventos: completo e
 * vazio (o link cliente não acompanha entidades; o bridge só publica os eventos) ou, com o relé ativo (que já manda os
 * snapshots do ClientLevel), um delta sem entidades, para não apagar o que o relé mostrou. Os eventos ficam numa fila
 * e saem no fim do tick do piloto, depois das respostas dos comandos daquele tick.
 */
final class PilotEvents {
    static final String TASK_PROGRESS = "player.task_progress";
    static final String TASK_FINISHED = "player.task_finished";
    private static final int MAX_QUEUED = 256;

    private static final ArrayDeque<Event> QUEUE = new ArrayDeque<>();

    private PilotEvents() {
    }

    /** Enfileira um evento com source = o jogador local (sai no próximo {@link #flush}). */
    static void queue(Minecraft minecraft, String type, Map<String, Value> data) {
        GameLinkConnection link = ClientRuntime.link();
        Event.Builder e = Event.newBuilder()
                .setType(type)
                .setTimestampMs(System.currentTimeMillis())
                .putAllData(data);
        LocalPlayer player = minecraft.player;
        if (player != null) {
            e.setSource(EntityRef.newBuilder()
                    .setGame(ModBridgeCore.GAME)
                    .setSession(link == null ? "" : link.sessionId())
                    .setId(player.getStringUUID()));
        }
        if (QUEUE.size() >= MAX_QUEUED) {
            QUEUE.pollFirst();
        }
        QUEUE.addLast(e.build());
    }

    /** Manda os eventos enfileirados num TickSnapshot do lado cliente (descarta sem link conectado). */
    static void flush(Minecraft minecraft) {
        if (QUEUE.isEmpty()) {
            return;
        }
        GameLinkConnection link = ClientRuntime.link();
        if (link == null || !link.isConnected()) {
            Log.debug("piloto automático: {} evento(s) descartado(s), link do cliente desconectado", QUEUE.size());
            QUEUE.clear();
            return;
        }
        long gen = link.generation();
        TickSnapshot.Builder snapshot = TickSnapshot.newBuilder()
                .setSide(Side.SIDE_CLIENT)
                // Sem relé: completo e sem entidades (o link cliente não tem nenhuma). Com relé: delta sem entidades.
                .setFull(!ClientRelay.isActive())
                .setGameTimeMs(minecraft.level == null ? 0L : minecraft.level.getGameTime() * Worlds.MS_PER_TICK)
                .addAllEvents(QUEUE);
        QUEUE.clear();
        if (!link.sendSnapshot(snapshot.setSeq(link.nextSnapshotSeq()).build(), gen)) {
            Log.warnRateLimited("autopilot-events", 10_000L,
                    "piloto automático: o snapshot com os eventos não foi enviado (link trocado ou fila cheia)");
        }
    }

    static void clear() {
        QUEUE.clear();
    }
}
