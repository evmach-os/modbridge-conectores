package com.evmach.modbridge.features.player;

import com.evmach.modbridge.features.util.ProtoValues;
import com.evmach.modbridge.protocol.v1.Event;
import com.evmach.modbridge.protocol.v1.Value;
import com.evmach.modbridge.server.EntityMapper;
import com.evmach.modbridge.server.ServerEvents;
import java.util.Map;
import net.minecraft.server.level.ServerPlayer;

/**
 * Eventos do piloto automático no lado servidor (protocolo 1.7), com {@code source} = o jogador (no relé, só ele os
 * recebe): {@code player.task_progress} ({@code action}, {@code step}, {@code detail}, {@code progress} 0..1) a cada
 * mudança de etapa e {@code player.task_finished} ({@code action}, {@code success}, {@code reason} e os dados da
 * ação) no fim de uma ação longa do servidor ({@code smelt}).
 */
final class PlayerTaskServerEvents {
    static final String TASK_PROGRESS = "player.task_progress";
    static final String TASK_FINISHED = "player.task_finished";

    private PlayerTaskServerEvents() {
    }

    /** Andamento: etapa nova (ou progresso relevante). {@code progress} &lt; 0 = sem valor. */
    static void progress(ServerPlayer player, String action, String step, String detail, double progress) {
        Event.Builder e = Event.newBuilder()
                .setType(TASK_PROGRESS)
                .setTimestampMs(System.currentTimeMillis())
                .setSource(EntityMapper.ref(player))
                .putData("action", ProtoValues.str(action))
                .putData("step", ProtoValues.str(step))
                .putData("detail", ProtoValues.str(detail));
        if (progress >= 0.0) {
            e.putData("progress", ProtoValues.num(Math.max(0.0, Math.min(1.0, progress))));
        }
        ServerEvents.emit(e);
    }

    /** Fim de uma ação longa do servidor (com sucesso ou não). */
    static void finished(ServerPlayer player, String action, boolean success, String reason, Map<String, Value> data) {
        Event.Builder e = Event.newBuilder()
                .setType(TASK_FINISHED)
                .setTimestampMs(System.currentTimeMillis())
                .setSource(EntityMapper.ref(player))
                .putData("action", ProtoValues.str(action))
                .putData("success", ProtoValues.bool(success));
        if (reason != null && !reason.isEmpty()) {
            e.putData("reason", ProtoValues.str(reason));
        }
        if (data != null) {
            for (Map.Entry<String, Value> kv : data.entrySet()) {
                if (!"action".equals(kv.getKey()) && !"success".equals(kv.getKey()) && !"reason".equals(kv.getKey())) {
                    e.putData(kv.getKey(), kv.getValue());
                }
            }
        }
        ServerEvents.emit(e);
    }
}
