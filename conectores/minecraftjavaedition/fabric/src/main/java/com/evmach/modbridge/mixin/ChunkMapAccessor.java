package com.evmach.modbridge.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.gen.Accessor;

import it.unimi.dsi.fastutil.ints.Int2ObjectMap;
import net.minecraft.server.level.ChunkMap;

/**
 * Entidades rastreadas pelo {@code ChunkMap} (id numérico -> {@code ChunkMap.TrackedEntity}), para o
 * escopo de leitura do relé ("só o que o servidor já manda ao jogador"). Os valores são lidos como
 * {@link TrackedEntityAccessor} (a classe vanilla é package-private).
 */
@Mixin(ChunkMap.class)
public interface ChunkMapAccessor {
    @Accessor("entityMap")
    Int2ObjectMap<TrackedEntityAccessor> modbridge$getEntityMap();
}
