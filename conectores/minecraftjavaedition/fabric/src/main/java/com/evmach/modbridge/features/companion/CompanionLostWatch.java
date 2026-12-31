package com.evmach.modbridge.features.companion;

import net.minecraft.world.entity.Entity;

/**
 * {@code companion.lost} (protocolo 1.9, CONTRACTS.md §22.4): o companheiro ficou além de {@code max(64,
 * max_distance_m)} do dono ({@code reason = "far"}; {@code max_distance_m} é o do follow em andamento) ou está em outra
 * dimensão ({@code "other_cell"}). Uma vez por afastamento: só volta a avisar depois de ficar de novo a menos do limite
 * menos {@value #HYSTERESIS} m, na mesma dimensão. Dono offline: não avalia (fica como estava). Só observa — trazer de
 * volta é decisão do host (o teleporte do follow continua sendo o do protocolo 1.8).
 */
final class CompanionLostWatch {
    /** Avalia a cada isto (ticks). */
    static final int INTERVAL = 20;
    /** Folga para "voltou": a menos de limite - isto (m). */
    static final double HYSTERESIS = 8.0;

    /** Resultado de uma avaliação: emitir agora (far/other_cell) ou nada. */
    enum Change { NONE, FAR, OTHER_CELL }

    private final CompanionEntity mob;
    private int cooldown;
    private boolean lost;

    CompanionLostWatch(CompanionEntity mob) {
        this.mob = mob;
    }

    /** A cada tick do servidor (ligado ou desligado). */
    void tick() {
        if (--this.cooldown > 0) {
            return;
        }
        this.cooldown = INTERVAL;
        Entity owner = this.mob.getOwner();
        if (owner == null || !owner.isAlive()) {
            return;
        }
        boolean sameWorld = owner.level() == this.mob.level();
        double threshold = this.mob.controller().lostDistance();
        double distance = sameWorld ? this.mob.distanceTo(owner) : -1.0;
        Change change = evaluate(this.lost, sameWorld, distance, threshold);
        this.lost = nextLost(this.lost, sameWorld, distance, threshold);
        switch (change) {
            case FAR -> CompanionControl.lost(this.mob, owner, distance, "far", threshold);
            case OTHER_CELL -> CompanionControl.lost(this.mob, owner, -1.0, "other_cell", threshold);
            default -> {
            }
        }
    }

    /** Regra pura: o que emitir dado o estado anterior ({@code wasLost}) e a medição. */
    static Change evaluate(boolean wasLost, boolean sameWorld, double distance, double threshold) {
        if (wasLost) {
            return Change.NONE;
        }
        if (!sameWorld) {
            return Change.OTHER_CELL;
        }
        return distance > threshold ? Change.FAR : Change.NONE;
    }

    /** Regra pura: continua "perdido"? Só deixa de estar na mesma dimensão e a menos de limite - folga. */
    static boolean nextLost(boolean wasLost, boolean sameWorld, double distance, double threshold) {
        if (!sameWorld) {
            return true;
        }
        if (distance > threshold) {
            return true;
        }
        return wasLost && distance > threshold - HYSTERESIS;
    }
}
