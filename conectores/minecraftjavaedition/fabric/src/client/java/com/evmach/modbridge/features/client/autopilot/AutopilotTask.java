package com.evmach.modbridge.features.client.autopilot;

import java.util.LinkedHashMap;
import java.util.Map;

import com.evmach.modbridge.protocol.v1.Value;

/**
 * Uma ação do piloto automático no cliente ({@code walk}, {@code mine_block}, {@code place}, {@code eat},
 * {@code collect}). Uma por vez; roda no começo do tick do cliente ({@code Minecraft#tick}, antes das teclas do
 * vanilla e do tick do jogador). {@link #begin} faz as checagens que dão para fazer na hora (o motivo de recusa vai
 * também na resposta do comando); {@link #tick} devolve null enquanto continua.
 */
abstract class AutopilotTask {
    final String action;
    final long requestId;
    final long startNanos = System.nanoTime();

    AutopilotTask(String action, long requestId) {
        this.action = action;
        this.requestId = requestId;
    }

    /** Resultado do fim de uma ação: sucesso, motivo (falha/interrupção) e os dados dela. */
    record Outcome(boolean success, String reason, Map<String, Value> data) {
        static Outcome ok() {
            return new Outcome(true, "", new LinkedHashMap<>());
        }

        static Outcome fail(String reason) {
            return new Outcome(false, reason, new LinkedHashMap<>());
        }

        Outcome with(String key, Value value) {
            data.put(key, value);
            return this;
        }
    }

    /**
     * Checagens e preparação no instante do comando (seleção da barra, ferramenta...). null = começou; senão a ação
     * termina na hora com esse resultado.
     */
    Outcome begin(Pilot pilot) {
        return null;
    }

    /** Um tick (jogador presente, sem tela aberta). null = continua. */
    abstract Outcome tick(Pilot pilot);

    /** Dados da resposta do comando, quando a ação começa (além de {@code action} e {@code started}). */
    void describeStart(Map<String, Value> data) {
    }

    /** Dados que vão em todo fim (inclusive interrupção), além dos do {@link Outcome}. */
    void describeEnd(Pilot pilot, Map<String, Value> data) {
    }

    /**
     * Solta o que for só desta ação (quebra em andamento, item em uso, slot anterior). As teclas e a mira o
     * {@link Autopilot} solta sozinho. Chamado uma vez, em qualquer fim. {@code pilot} pode não ter jogador.
     */
    void release(Pilot pilot) {
    }

    /** true enquanto esta ação comanda o ataque (o {@code continueAttack} do vanilla fica de fora). */
    boolean ownsAttack() {
        return false;
    }

    /** true = a ação responde o comando no fim (place), em vez de responder na hora e terminar por evento. */
    boolean repliesAtEnd() {
        return false;
    }

    /** Prazo (System.nanoTime) para ações que respondem no fim; 0 = sem prazo. */
    long deadlineNanos() {
        return 0L;
    }

    /** Ms desde o início. */
    long elapsedMs() {
        return (System.nanoTime() - startNanos) / 1_000_000L;
    }
}
