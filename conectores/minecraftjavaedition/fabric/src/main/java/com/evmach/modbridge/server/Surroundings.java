package com.evmach.modbridge.server;

import com.evmach.modbridge.core.Values;
import com.evmach.modbridge.protocol.v1.EntityState;

import net.minecraft.core.BlockPos;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.tags.FluidTags;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.block.state.BlockState;

/**
 * O que há em volta de uma entidade, para os reflexos (pacote de aprendizado do Minecraft no host): água perto (e
 * onde), lava perto e queda perto. Só o companheiro recebe isto (o mapeador chama para ele): é uma varredura pequena de
 * blocos, barata, mas não precisa rodar para cada mob da lista.
 *
 * <p>Extras escritos em {@code EntityState.extra}:
 * <ul>
 *   <li>{@code in_lava} (bool): dentro da lava agora;</li>
 *   <li>{@code water_near} (bool) e, se houver, {@code water_pos} (Vec3, o centro do bloco de água mais perto, num
 *       raio de {@value #WATER_RADIUS} blocos e de {@value #WATER_BELOW} abaixo a {@value #WATER_ABOVE} acima dos
 *       pés);</li>
 *   <li>{@code lava_near} (bool): lava a até {@value #LAVA_RADIUS} blocos;</li>
 *   <li>{@code drop_near} (bool): um buraco de {@value #DROP_DEPTH}+ blocos (queda que machuca) a 1–2 blocos, em
 *       qualquer das 8 direções.</li>
 * </ul>
 * Blocos de chunks não carregados contam como "nada" (sem água, sem lava, sem queda).
 */
public final class Surroundings {
    /** Raio horizontal da busca por água (blocos). */
    public static final int WATER_RADIUS = 8;
    /** Quantos blocos abaixo dos pés procurar água. */
    public static final int WATER_BELOW = 3;
    /** Quantos blocos acima dos pés procurar água. */
    public static final int WATER_ABOVE = 1;
    /** Raio da busca por lava (blocos). */
    public static final int LAVA_RADIUS = 3;
    /** Profundidade mínima (blocos sem chão) para contar como queda perigosa: cair mais de 3 blocos machuca. */
    public static final int DROP_DEPTH = 4;

    private static final int[][] DIRECTIONS = {
        {1, 0}, {-1, 0}, {0, 1}, {0, -1}, {1, 1}, {1, -1}, {-1, 1}, {-1, -1},
    };

    private Surroundings() {
    }

    /** Escreve os extras de arredores em {@code b} (só no lado servidor; no cliente não faz nada). */
    public static void put(EntityState.Builder b, Entity entity) {
        Level level = entity.level();
        if (!(level instanceof ServerLevel)) {
            return;
        }
        b.putExtra("in_lava", Values.of(entity.isInLava()));
        BlockPos feet = entity.blockPosition();

        BlockPos water = nearestWater(level, feet);
        b.putExtra("water_near", Values.of(water != null));
        if (water != null) {
            b.putExtra("water_pos", Values.of(EntityMapper.fromVec3(net.minecraft.world.phys.Vec3.atBottomCenterOf(water))));
        }
        b.putExtra("lava_near", Values.of(lavaNear(level, feet)));
        b.putExtra("drop_near", Values.of(dropNear(level, feet)));
    }

    /** O bloco de água mais perto dos pés (distância ao quadrado), ou null. */
    static BlockPos nearestWater(Level level, BlockPos feet) {
        BlockPos.MutableBlockPos p = new BlockPos.MutableBlockPos();
        BlockPos best = null;
        int bestDist = Integer.MAX_VALUE;
        for (int dy = -WATER_BELOW; dy <= WATER_ABOVE; dy++) {
            for (int dx = -WATER_RADIUS; dx <= WATER_RADIUS; dx++) {
                for (int dz = -WATER_RADIUS; dz <= WATER_RADIUS; dz++) {
                    int dist = dx * dx + dy * dy + dz * dz;
                    if (dist >= bestDist || dx * dx + dz * dz > WATER_RADIUS * WATER_RADIUS) {
                        continue;
                    }
                    p.set(feet.getX() + dx, feet.getY() + dy, feet.getZ() + dz);
                    if (level.isLoaded(p) && level.getFluidState(p).is(FluidTags.WATER)) {
                        best = p.immutable();
                        bestDist = dist;
                    }
                }
            }
        }
        return best;
    }

    /** Lava a até {@link #LAVA_RADIUS} blocos (de 2 abaixo a 1 acima dos pés)? */
    static boolean lavaNear(Level level, BlockPos feet) {
        BlockPos.MutableBlockPos p = new BlockPos.MutableBlockPos();
        for (int dy = -2; dy <= 1; dy++) {
            for (int dx = -LAVA_RADIUS; dx <= LAVA_RADIUS; dx++) {
                for (int dz = -LAVA_RADIUS; dz <= LAVA_RADIUS; dz++) {
                    p.set(feet.getX() + dx, feet.getY() + dy, feet.getZ() + dz);
                    if (level.isLoaded(p) && level.getFluidState(p).is(FluidTags.LAVA)) {
                        return true;
                    }
                }
            }
        }
        return false;
    }

    /**
     * Uma queda perigosa a 1–2 blocos? Numa das 8 direções, a coluna na altura dos pés está livre e não há chão nos
     * {@link #DROP_DEPTH} blocos abaixo dela (água embaixo amortece: não conta).
     */
    static boolean dropNear(Level level, BlockPos feet) {
        BlockPos.MutableBlockPos p = new BlockPos.MutableBlockPos();
        for (int[] d : DIRECTIONS) {
            for (int step = 1; step <= 2; step++) {
                int x = feet.getX() + d[0] * step;
                int z = feet.getZ() + d[1] * step;
                p.set(x, feet.getY(), z);
                if (!level.isLoaded(p) || solid(level, p)) {
                    break; // parede (ou chunk descarregado): por aqui não cai
                }
                if (openBelow(level, p, x, feet.getY(), z)) {
                    return true;
                }
            }
        }
        return false;
    }

    private static boolean openBelow(Level level, BlockPos.MutableBlockPos p, int x, int y, int z) {
        for (int down = 1; down <= DROP_DEPTH; down++) {
            p.set(x, y - down, z);
            if (!level.isLoaded(p) || solid(level, p) || !level.getFluidState(p).isEmpty()) {
                return false;
            }
        }
        return true;
    }

    private static boolean solid(Level level, BlockPos pos) {
        BlockState state = level.getBlockState(pos);
        return !state.getCollisionShape(level, pos).isEmpty();
    }
}
