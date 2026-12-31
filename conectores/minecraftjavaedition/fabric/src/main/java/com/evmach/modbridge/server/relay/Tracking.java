package com.evmach.modbridge.server.relay;

import com.evmach.modbridge.mixin.ChunkMapAccessor;
import com.evmach.modbridge.mixin.TrackedEntityAccessor;

import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.world.entity.Entity;

/**
 * "O que o servidor já rastreia para o jogador": as mesmas entidades que o cliente dele recebe
 * ({@code ChunkMap.TrackedEntity.seenBy}). Só na thread do servidor.
 */
public final class Tracking {
    private Tracking() {
    }

    /** true se a entidade é o próprio jogador ou está pareada (enviada) com o cliente dele. */
    public static boolean isTrackedBy(Entity entity, ServerPlayer player) {
        if (entity == null || player == null) {
            return false;
        }
        if (entity == player) {
            return true;
        }
        if (!(entity.level() instanceof ServerLevel level) || level != player.level()) {
            return false;
        }
        TrackedEntityAccessor tracked = ((ChunkMapAccessor) level.getChunkSource().chunkMap)
                .modbridge$getEntityMap().get(entity.getId());
        return tracked != null && tracked.modbridge$getSeenBy().contains(player.connection);
    }

    /**
     * Reavalia o rastreamento de todas as entidades para este jogador (o mesmo que o vanilla faz quando
     * ele se move): usado quando o handshake termina para parear companheiros antes ocultos.
     */
    public static void resync(ServerPlayer player) {
        player.level().getChunkSource().move(player);
    }
}
