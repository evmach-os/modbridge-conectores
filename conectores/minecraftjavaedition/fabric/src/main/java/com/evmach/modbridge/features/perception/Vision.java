package com.evmach.modbridge.features.perception;

import com.evmach.modbridge.protocol.v1.PerceptionParams;
import com.evmach.modbridge.protocol.v1.SeenEntity;
import com.evmach.modbridge.server.EntityMapper;
import java.util.ArrayList;
import java.util.Comparator;
import java.util.List;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.EntityType;
import net.minecraft.world.entity.LivingEntity;
import net.minecraft.world.level.ClipContext;
import net.minecraft.world.level.Level;
import net.minecraft.world.phys.AABB;
import net.minecraft.world.phys.BlockHitResult;
import net.minecraft.world.phys.HitResult;
import net.minecraft.world.phys.Vec3;

/** Visão: campo de visão (a partir da cabeça) + linha de visada por raycast de blocos. */
public final class Vision {
    /** Limite de segurança para o alcance (evita varrer/raycast em chunks distantes). */
    public static final double MAX_RANGE = 128.0;

    private Vision() {
    }

    /** Entidades vivas vistas pelo observador (só as com linha de visada), da mais próxima à mais distante. */
    public static List<SeenEntity> see(Entity observer, PerceptionParams params) {
        Level level = observer.level();
        double range = Math.min(Math.max(params.getVisionRangeM(), 0.0), MAX_RANGE);
        List<SeenEntity> out = new ArrayList<>();
        if (range <= 0.0) {
            return out;
        }
        Vec3 eye = observer.getEyePosition();
        float yaw = observer instanceof LivingEntity living ? living.getYHeadRot() : observer.getYRot();
        Vec3 look = Vec3.directionFromRotation(observer.getXRot(), yaw);
        double halfFov = Math.max(0.0, Math.min(360.0, params.getFovDeg())) / 2.0;
        AABB box = observer.getBoundingBox().inflate(range);
        List<LivingEntity> candidates = level.getEntitiesOfClass(LivingEntity.class, box,
                e -> e != observer && e.isAlive() && !e.isSpectator() && !e.isInvisible());
        double range2 = range * range;
        for (LivingEntity target : candidates) {
            Vec3 targetEye = target.getEyePosition();
            Vec3 center = target.getBoundingBox().getCenter();
            double d2 = eye.distanceToSqr(targetEye);
            if (d2 > range2) {
                continue;
            }
            double distance = Math.sqrt(d2);
            double angle = angleDeg(look, targetEye.subtract(eye));
            double angleCenter = angleDeg(look, center.subtract(eye));
            double best = Math.min(angle, angleCenter);
            if (best > halfFov) {
                continue;
            }
            boolean los = !params.getOcclusion()
                    || hasLineOfSight(level, observer, eye, targetEye)
                    || hasLineOfSight(level, observer, eye, center);
            if (!los) {
                continue;
            }
            out.add(SeenEntity.newBuilder()
                    .setEntity(EntityMapper.ref(target))
                    .setDistance(distance)
                    .setAngleDeg((float) best)
                    .setLineOfSight(true)
                    .setPosition(EntityMapper.fromVec3(target.position()))
                    .setType(EntityType.getKey(target.getType()).toString())
                    .build());
        }
        out.sort(Comparator.comparingDouble(SeenEntity::getDistance));
        return out;
    }

    static double angleDeg(Vec3 look, Vec3 dir) {
        double len = dir.length();
        if (len < 1.0E-6) {
            return 0.0;
        }
        double cos = look.dot(dir) / (look.length() * len);
        cos = Math.max(-1.0, Math.min(1.0, cos));
        return Math.toDegrees(Math.acos(cos));
    }

    /** Raycast de blocos (colisão, sem fluidos) do olho do observador até o ponto. */
    static boolean hasLineOfSight(Level level, Entity observer, Vec3 from, Vec3 to) {
        if (!level.hasChunkAt(net.minecraft.core.BlockPos.containing(to))) {
            return false;
        }
        BlockHitResult hit = level.clip(new ClipContext(from, to, ClipContext.Block.COLLIDER, ClipContext.Fluid.NONE, observer));
        if (hit.getType() == HitResult.Type.MISS) {
            return true;
        }
        return hit.getLocation().distanceToSqr(to) < 0.01;
    }
}
