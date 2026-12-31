package com.evmach.modbridge.mixin;

import java.util.Set;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.gen.Accessor;

import net.minecraft.server.network.ServerPlayerConnection;

/** Conexões dos jogadores que recebem uma entidade ({@code ChunkMap.TrackedEntity.seenBy}). */
@Mixin(targets = "net.minecraft.server.level.ChunkMap$TrackedEntity")
public interface TrackedEntityAccessor {
    @Accessor("seenBy")
    Set<ServerPlayerConnection> modbridge$getSeenBy();
}
