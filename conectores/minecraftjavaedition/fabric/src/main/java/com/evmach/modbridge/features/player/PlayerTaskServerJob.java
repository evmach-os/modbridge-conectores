package com.evmach.modbridge.features.player;

import com.evmach.modbridge.protocol.v1.CommandResult;
import net.minecraft.server.level.ServerPlayer;

/**
 * Consulta do lado servidor calculada em pedaços por tick (protocolo 1.7: {@code path}, {@code scan} e o
 * {@code craft} que espera o índice de receitas): responde quando termina, ou com o que tiver quando o prazo da
 * resposta chega. Só na thread do servidor.
 */
interface PlayerTaskServerJob {
    /**
     * Trabalha até {@code deadlineNanos} ({@code System.nanoTime()}). Devolve o resultado quando terminou, ou null
     * para continuar no próximo tick. {@code last}: o prazo da resposta chegou — devolve o melhor que tiver (nunca
     * null), marcado como parcial.
     */
    CommandResult step(ServerPlayer player, long deadlineNanos, boolean last);

    /** Limpeza, sempre chamada no fim (respondeu, foi cancelada ou o servidor parou). */
    default void release() {
    }
}
