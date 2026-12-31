package com.evmach.modbridge.features.companion;

import com.evmach.modbridge.features.util.ProtoValues;
import com.evmach.modbridge.protocol.v1.Event;
import com.evmach.modbridge.protocol.v1.Value;
import com.evmach.modbridge.server.EntityMapper;
import com.evmach.modbridge.server.ServerEvents;
import java.util.LinkedHashMap;
import java.util.Map;
import net.minecraft.server.level.ServerLevel;

/**
 * Base das ações longas do companheiro (protocolo 1.6: craft, place; protocolo 1.8: break_block, walk), um passo por
 * tick do servidor, executadas pelo {@link CompanionController} como ação principal. Só executam o pedido: onde ir, o
 * que quebrar e em que ordem é decisão do host (protocolo 1.8 aposentou as macros explore/obtain/staircase, com a
 * supervisão de distância do dono que vinha com elas). Andamento pelo evento {@code companion.task_progress} a cada
 * mudança de etapa.
 */
abstract class CompanionTask {
    static final String TASK_PROGRESS = "companion.task_progress";

    /** Fim de uma tarefa: o controlador completa os dados com {@link #finish}. */
    record Result(boolean success, String reason, Map<String, Value> extra) {
        static Result ok() {
            return new Result(true, "", null);
        }

        static Result fail(String reason) {
            return new Result(false, reason, null);
        }

        static Result fail(String reason, Map<String, Value> extra) {
            return new Result(false, reason, extra);
        }
    }

    protected final CompanionEntity mob;
    protected final CompanionController controller;
    private final String action;

    private String step = "";

    CompanionTask(CompanionEntity mob, CompanionController controller, String action) {
        this.mob = mob;
        this.controller = controller;
        this.action = action;
    }

    /** Nome da ação no protocolo ("craft", "break_block"...). */
    final String action() {
        return this.action;
    }

    /** Timeout total (ticks). */
    abstract int timeoutTicks();

    /** Trabalho de um tick; null enquanto continua. */
    protected abstract Result work(ServerLevel level, long now);

    /** Dados do {@code companion.action_finished} desta tarefa (além de success/reason). */
    protected abstract Map<String, Value> data();

    /** Para o que estiver fazendo no mundo (rachaduras, navegação). */
    protected void interruptWork(ServerLevel level) {
    }

    /** Limpeza do fim, sempre chamada (mesa colocada, arma na mão...). */
    protected void cleanup(ServerLevel level) {
    }

    /** Um passo (chamado pelo controlador); null enquanto continua. */
    final Result tick(ServerLevel level, long now) {
        return this.work(level, now);
    }

    /** Fim: para o trabalho, limpa e monta os dados ({@code extra} por cima dos da tarefa). */
    final Map<String, Value> finish(ServerLevel level, Map<String, Value> extra) {
        this.interruptWork(level);
        this.cleanup(level);
        Map<String, Value> out = new LinkedHashMap<>();
        Map<String, Value> own = this.data();
        if (own != null) {
            out.putAll(own);
        }
        if (extra != null) {
            out.putAll(extra);
        }
        return out;
    }

    // ================================================================== andamento

    /** Etapa atual; emite {@code companion.task_progress} quando a etapa muda. progress &lt; 0 = sem valor. */
    protected final void step(String step, String detail, double progress) {
        if (!step.equals(this.step)) {
            this.step = step;
            this.emit(step, detail, progress);
        }
    }

    /** Emite {@code companion.task_progress} sempre (ex.: um por ponto do walk). progress &lt; 0 = sem valor. */
    protected final void emit(String step, String detail, double progress) {
        Event.Builder e = Event.newBuilder()
                .setType(TASK_PROGRESS)
                .setTimestampMs(System.currentTimeMillis())
                .setSource(EntityMapper.ref(this.mob))
                .putData("action", ProtoValues.str(this.action))
                .putData("step", ProtoValues.str(step))
                .putData("detail", ProtoValues.str(detail));
        if (progress >= 0.0) {
            e.putData("progress", ProtoValues.num(Math.max(0.0, Math.min(1.0, progress))));
        }
        ServerEvents.emit(e);
    }
}
