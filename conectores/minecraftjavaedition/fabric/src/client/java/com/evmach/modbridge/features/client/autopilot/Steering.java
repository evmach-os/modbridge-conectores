package com.evmach.modbridge.features.client.autopilot;

import net.minecraft.client.player.LocalPlayer;
import net.minecraft.core.BlockPos;
import net.minecraft.tags.BlockTags;
import net.minecraft.tags.FluidTags;
import net.minecraft.util.Mth;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.material.FluidState;
import net.minecraft.world.phys.Vec3;

/**
 * Como o piloto anda até um ponto, igual a um jogador no teclado: vira (mira suave) e aperta frente/lados, pula
 * degraus de 1 bloco e obstáculos baixos, segura o pulo na água (nada) e na escada de mão (sobe) e corre se pedido.
 * Antes de cada passo olha as colunas à frente: nunca entra em lava/fogo/bloco que machuca e nunca anda para uma
 * queda de mais de {@link #MAX_FALL} blocos (na água não há queda). Diante de um perigo, para e agacha (o agachar do
 * vanilla não deixa cair da beirada).
 */
final class Steering {
    /** Queda máxima aceita (blocos): 3 não tira vida. */
    static final int MAX_FALL = com.evmach.modbridge.core.Capabilities.PLAYER_AUTOPILOT_MAX_FALL;

    static final String HAZARD_LAVA = "lava";
    static final String HAZARD_FIRE = "fire";
    static final String HAZARD_DAMAGE = "damage";
    static final String HAZARD_FALL = "fall";

    /** Deslocamento lateral (m) das colunas extras olhadas para lava/fogo (largura do jogador). */
    private static final double SIDE = 0.3;

    /** O que um pulo sobe (m): um bloco. */
    static final double MAX_STEP_UP = 1.3;

    private Steering() {
    }

    /**
     * O degrau à frente (direção unitária) dá para subir pulando? A célula acima dele livre (é de UM bloco) e espaço
     * para a cabeça. Parede de 2 ou 3 blocos: não adianta pular.
     */
    static boolean canHop(Level level, Vec3 pos, double ux, double uz) {
        BlockPos feet = BlockPos.containing(pos.x, pos.y + 0.01, pos.z);
        BlockPos front = BlockPos.containing(pos.x + ux * 0.8, pos.y + 0.01, pos.z + uz * 0.8);
        return free(level, feet.above(2)) && free(level, front.above(1)) && free(level, front.above(2));
    }

    private static boolean free(Level level, BlockPos p) {
        return level.getBlockState(p).getCollisionShape(level, p).isEmpty();
    }

    /**
     * Um tick de "andar até {@code target}" (pés do jogador → ponto). Devolve o perigo à frente (e para, agachado) ou
     * null se andou. {@code sprint} corre quando o ponto ainda está a mais de {@code slowRadius}.
     */
    static String drive(PilotControls controls, LocalPlayer player, Level level, Vec3 target, boolean sprint,
            double slowRadius) {
        Vec3 pos = player.position();
        double dx = target.x - pos.x;
        double dz = target.z - pos.z;
        double h = Math.sqrt(dx * dx + dz * dz);
        double dy = target.y - pos.y;
        boolean inFluid = player.isInWater() || player.isInLava();
        boolean climbing = player.onClimbable();
        controls.halt();
        if (h > 0.08) {
            String hazard = hazardAhead(level, player, dx / h, dz / h, h);
            if (hazard != null) {
                controls.sneak = !inFluid && !climbing;
                return hazard;
            }
            controls.moveToward(dx, dz);
        }
        boolean jump;
        if (inFluid) {
            // Nadando: sobe (e sai da água) a não ser que o ponto esteja abaixo.
            jump = dy > -0.4 || player.horizontalCollision;
        } else if (climbing) {
            jump = dy > 0.3;
        } else if (player.onGround()) {
            boolean stepUp = dy > 0.6 && dy <= MAX_STEP_UP && h < 1.4;
            boolean bump = player.horizontalCollision && h > 0.35 && dy > -0.6 && dy <= MAX_STEP_UP
                    && canHop(level, pos, dx / h, dz / h);
            jump = stepUp || bump;
        } else {
            jump = false;
        }
        controls.jump = jump;
        controls.sprint = sprint && h > slowRadius && !inFluid && !climbing;
        return null;
    }

    /** Força um pulo neste tick (tentativa de destravar). */
    static void hop(PilotControls controls) {
        controls.jump = true;
    }

    // ---------------------------------------------------------------- perigos

    /**
     * Perigo nas colunas à frente na direção (ux, uz) unitária: lava/fogo/dano no pé, na cabeça ou no chão, ou uma
     * queda de mais de {@link #MAX_FALL}. Olha a ~0,5 m e mais longe com a velocidade (até o ponto + 0,3 m); lava e
     * fogo também ±0,3 m para os lados. null = seguro.
     */
    static String hazardAhead(Level level, LocalPlayer player, double ux, double uz, double distToTarget) {
        Vec3 pos = player.position();
        double speed = player.getDeltaMovement().horizontalDistance();
        double far = Math.min(distToTarget + 0.3, 0.75 + speed * 3.0);
        double near = Math.min(0.5, far);
        boolean noFall = player.isInWater() || player.onClimbable() || player.getAbilities().flying
                || player.isFallFlying();
        for (double d : new double[] {near, far}) {
            double x = pos.x + ux * d;
            double z = pos.z + uz * d;
            String hazard = column(level, x, pos.y, z, !noFall);
            if (hazard != null) {
                return hazard;
            }
            for (int side = -1; side <= 1; side += 2) {
                String lateral = column(level, x - uz * SIDE * side, pos.y, z + ux * SIDE * side, false);
                if (lateral != null) {
                    return lateral;
                }
            }
        }
        return null;
    }

    /** Uma coluna à frente: pé e cabeça (e o degrau, se for subir) e, com {@code checkFall}, o chão abaixo. */
    private static String column(Level level, double x, double y, double z, boolean checkFall) {
        BlockPos feet = new BlockPos(Mth.floor(x), Mth.floor(y + 0.01), Mth.floor(z));
        if (!level.isLoaded(feet)) {
            return null; // não sabe: o "travou" decide
        }
        for (int k = 0; k <= 1; k++) {
            BlockPos c = feet.above(k);
            String hurt = hurtful(level.getBlockState(c));
            if (hurt != null) {
                return hurt;
            }
        }
        BlockState feetState = level.getBlockState(feet);
        if (solid(level, feet, feetState)) {
            // Degrau: o pé vai para cima dele (não pode ser magma); a nova cabeça também não pode ter lava/fogo.
            String ground = hurtfulGround(feetState);
            return ground != null ? ground : hurtful(level.getBlockState(feet.above(2)));
        }
        if (!checkFall) {
            return null;
        }
        int drop = 0;
        for (int k = 1; k <= MAX_FALL + 2; k++) {
            BlockPos c = feet.below(k);
            BlockState s = level.getBlockState(c);
            FluidState fluid = s.getFluidState();
            if (fluid.is(FluidTags.LAVA)) {
                return HAZARD_LAVA;
            }
            if (fluid.is(FluidTags.WATER)) {
                return null; // cai na água: sem dano
            }
            if (s.is(BlockTags.CLIMBABLE)) {
                return null; // escada/cipó: dá para segurar
            }
            if (solid(level, c, s)) {
                return hurtfulGround(s);
            }
            drop++;
            if (drop > MAX_FALL) {
                return HAZARD_FALL;
            }
        }
        return HAZARD_FALL;
    }

    /** O bloco (no pé ou na cabeça) machuca: lava, fogo, fogueira, cacto, arbusto de frutas, rosa do wither, neve fofa. */
    static String hurtful(BlockState state) {
        if (state.getFluidState().is(FluidTags.LAVA)) {
            return HAZARD_LAVA;
        }
        if (state.is(BlockTags.FIRE) || state.is(BlockTags.CAMPFIRES)) {
            return HAZARD_FIRE;
        }
        if (state.is(Blocks.CACTUS) || state.is(Blocks.SWEET_BERRY_BUSH) || state.is(Blocks.WITHER_ROSE)
                || state.is(Blocks.POWDER_SNOW)) {
            return HAZARD_DAMAGE;
        }
        return null;
    }

    /** Chão que machuca: bloco de magma e fogueira. */
    private static String hurtfulGround(BlockState state) {
        if (state.is(Blocks.MAGMA_BLOCK)) {
            return HAZARD_DAMAGE;
        }
        if (state.is(BlockTags.CAMPFIRES)) {
            return HAZARD_FIRE;
        }
        return null;
    }

    static boolean solid(Level level, BlockPos pos, BlockState state) {
        return !state.getCollisionShape(level, pos).isEmpty();
    }

    // ---------------------------------------------------------------- travou

    /**
     * "Travou": sem avançar (marcador igual e distância sem cair {@link #MIN_GAIN} m) por {@link #LIMIT_TICKS} ticks
     * (~3 s). No meio do caminho pede um pulo para tentar destravar.
     */
    static final class StuckWatch {
        static final int LIMIT_TICKS = (int) (com.evmach.modbridge.core.Capabilities.PLAYER_AUTOPILOT_STUCK_MS / 50L);
        static final double MIN_GAIN = 0.25;

        private int marker = Integer.MIN_VALUE;
        private double best = Double.MAX_VALUE;
        private int ticks;

        void reset() {
            marker = Integer.MIN_VALUE;
            best = Double.MAX_VALUE;
            ticks = 0;
        }

        /** Atualiza com o marcador (ex.: índice do ponto) e a distância até ele; true = travou. */
        boolean update(int marker, double distance) {
            if (marker != this.marker || distance < best - MIN_GAIN) {
                this.marker = marker;
                best = distance;
                ticks = 0;
                return false;
            }
            ticks++;
            return ticks >= LIMIT_TICKS;
        }

        /** true nos ticks em que vale tentar um pulo (1 s e 2 s sem avançar). */
        boolean wantsHop() {
            return ticks == 20 || ticks == 40;
        }
    }
}
