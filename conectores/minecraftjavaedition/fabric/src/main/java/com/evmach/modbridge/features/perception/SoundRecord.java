package com.evmach.modbridge.features.perception;

import net.minecraft.resources.ResourceKey;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.level.Level;
import net.minecraft.world.phys.Vec3;

/**
 * Um som tocado no servidor.
 *
 * @param seq       número crescente (identifica o som no buffer)
 * @param sound     id do som, ex.: "minecraft:entity.zombie.ambient"
 * @param category  categoria genérica ("hostile", "block", "player"...)
 * @param source    entidade que emitiu, se conhecida (pode já ter sido removida)
 * @param tick      tick do servidor em que tocou
 */
public record SoundRecord(long seq, ResourceKey<Level> dimension, String sound, Vec3 position, float volume,
                          String category, Entity source, long timestampMs, long tick) {
}
