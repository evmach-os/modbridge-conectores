package com.evmach.modbridge.server;

import com.evmach.modbridge.protocol.v1.Value;
import java.util.Map;

/**
 * Entidade que controla a própria animação (ex.: o companheiro, com animação sincronizada para o
 * renderer). O {@link EntityMapper} usa este valor em {@code EntityState.animation} quando não há
 * uma animação genérica ativa em {@link Animations}.
 */
public interface AnimatedEntity {
    /** Nome da animação atual, ou "" se nenhuma. */
    String modbridgeAnimation();

    /**
     * Pose própria para {@code EntityState.pose} (protocolo 1.6: "shutdown" do companheiro desligado), ou ""
     * para a pose genérica de {@link EntityMapper#pose}.
     */
    default String modbridgePose() {
        return "";
    }

    /** Extras próprios para {@code EntityState.extra} (protocolo 1.6: "powered", "expression"...). */
    default Map<String, Value> modbridgeExtras() {
        return Map.of();
    }
}
