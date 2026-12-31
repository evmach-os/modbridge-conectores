package com.evmach.modbridge.features.perception;

import com.evmach.modbridge.protocol.v1.HeardSound;
import com.evmach.modbridge.protocol.v1.PerceptionParams;
import com.evmach.modbridge.server.EntityMapper;
import net.minecraft.core.BlockPos;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.phys.Vec3;

/**
 * Audição: alcance = max(hearing_range_m, 16 * volume) (como a atenuação vanilla), volume percebido
 * = volume_fonte * (1 - d/alcance), e oclusão simples: cada bloco sólido no caminho entre o som e o
 * ouvido multiplica por 0,5 (no máximo 4 blocos).
 */
public final class Hearing {
    /** Limite de segurança do alcance (trovão tem volume 10000). */
    public static final double MAX_RANGE = 256.0;
    /** Acima disso não faz o teste de oclusão (bloco a bloco). */
    private static final double OCCLUSION_MAX_DISTANCE = 64.0;
    private static final int MAX_OCCLUDERS = 4;
    private static final double STEP = 0.5;

    private Hearing() {
    }

    /** Avalia um som para um observador. null = não ouviu (outro mundo, longe ou baixo demais). */
    public static HeardSound hear(Entity observer, PerceptionParams params, SoundRecord sound) {
        Level level = observer.level();
        if (!level.dimension().equals(sound.dimension())) {
            return null;
        }
        if (sound.source() == observer) {
            return null;
        }
        Vec3 ear = observer.getEyePosition();
        double d = ear.distanceTo(sound.position());
        double range = Math.min(MAX_RANGE, Math.max(params.getHearingRangeM(), 16.0 * sound.volume()));
        if (range <= 0.0 || d > range) {
            return null;
        }
        double attenuation = Math.max(0.0, Math.min(1.0, 1.0 - d / range));
        double perceived = Math.min(1.0, Math.max(0.0, sound.volume())) * attenuation;
        int occluders = 0;
        if (params.getOcclusion() && d <= OCCLUSION_MAX_DISTANCE) {
            occluders = countOccluders(level, sound.position(), ear);
            perceived *= Math.pow(0.5, occluders);
        }
        if (perceived < params.getHearingThreshold() || perceived <= 0.0) {
            return null;
        }
        HeardSound.Builder b = HeardSound.newBuilder()
                .setSound(sound.sound())
                .setPosition(EntityMapper.fromVec3(sound.position()))
                .setDistance(d)
                .setVolume((float) perceived)
                .setSourceVolume(sound.volume())
                .setTimestampMs(sound.timestampMs())
                .setOccluded(occluders > 0)
                .setCategory(sound.category());
        if (sound.source() != null) {
            b.setSource(EntityMapper.ref(sound.source()));
        }
        return b.build();
    }

    /** Blocos sólidos (opacos, cubo inteiro) no segmento, sem contar os blocos das pontas. */
    static int countOccluders(Level level, Vec3 from, Vec3 to) {
        BlockPos start = BlockPos.containing(from);
        BlockPos end = BlockPos.containing(to);
        Vec3 delta = to.subtract(from);
        double length = delta.length();
        if (length < 1.0E-6) {
            return 0;
        }
        int steps = (int) Math.ceil(length / STEP);
        long last = Long.MIN_VALUE;
        int count = 0;
        for (int i = 1; i < steps; i++) {
            Vec3 p = from.add(delta.scale((double) i / steps));
            BlockPos pos = BlockPos.containing(p);
            long key = pos.asLong();
            if (key == last || pos.equals(start) || pos.equals(end)) {
                continue;
            }
            last = key;
            if (!level.hasChunkAt(pos)) {
                continue;
            }
            BlockState state = level.getBlockState(pos);
            if (state.isSolidRender()) {
                count++;
                if (count >= MAX_OCCLUDERS) {
                    return count;
                }
            }
        }
        return count;
    }
}
