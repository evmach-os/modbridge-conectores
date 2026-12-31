package com.evmach.modbridge.features.companion;

import com.evmach.modbridge.core.Log;

/**
 * Cronômetro das partes pesadas do parceiro (índice de receitas, planejamento, varreduras, primeiro tick das tarefas).
 * Passou de {@link #SLOW_MS}: registra no log, no máximo uma vez por minuto para o mesmo rótulo. Regra geral: nenhuma
 * tarefa do parceiro passa de ~5 ms por tick; o que for pesado vai em pedaços ou fora da thread do servidor.
 */
final class CompanionPerf {
    /** Acima disto (em ms), a medição vai para o log. */
    static final long SLOW_MS = 20L;
    /** Intervalo mínimo entre dois registros do mesmo rótulo. */
    private static final long LOG_INTERVAL_MS = 60_000L;

    private CompanionPerf() {
    }

    /** Início da medição ({@link System#nanoTime()}). */
    static long start() {
        return System.nanoTime();
    }

    /** Fim da medição: registra se passou de {@link #SLOW_MS}. Devolve o tempo gasto em ms. */
    static long end(String label, long startNanos) {
        long ms = (System.nanoTime() - startNanos) / 1_000_000L;
        if (ms > SLOW_MS) {
            Log.infoRateLimited("companion.perf." + label, LOG_INTERVAL_MS,
                    "Parceiro: {} levou {} ms (limite {} ms)", label, ms, SLOW_MS);
        }
        return ms;
    }
}
