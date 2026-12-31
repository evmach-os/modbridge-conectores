package com.evmach.modbridge.server.handlers;

import java.util.List;
import java.util.Set;

import com.evmach.modbridge.protocol.v1.Command;
import com.evmach.modbridge.protocol.v1.CommandResult;
import com.evmach.modbridge.protocol.v1.GetPlayersResponse;
import com.evmach.modbridge.protocol.v1.TeleportRequest;
import com.evmach.modbridge.server.EntityMapper;
import com.evmach.modbridge.server.NpcOrders;
import com.evmach.modbridge.server.Results;
import com.evmach.modbridge.server.ServerCommandRouter;
import com.evmach.modbridge.server.Worlds;

import net.minecraft.core.BlockPos;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.util.Mth;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.LivingEntity;
import net.minecraft.world.entity.PathfinderMob;
import net.minecraft.world.entity.Relative;
import net.minecraft.world.level.Level;

/** get_players e teleport (lado servidor). */
public final class PlayerHandlers {
    private PlayerHandlers() {
    }

    public static void register() {
        ServerCommandRouter.registerDefault(Command.OpCase.GET_PLAYERS, PlayerHandlers::getPlayers);
        ServerCommandRouter.registerDefault(Command.OpCase.TELEPORT, PlayerHandlers::teleport);
    }

    /** Jogador principal: o dono do mundo (integrado) ou o primeiro conectado. */
    public static ServerPlayer mainPlayer(MinecraftServer server) {
        List<ServerPlayer> players = server.getPlayerList().getPlayers();
        for (ServerPlayer p : players) {
            if (EntityMapper.isLocalPlayer(p)) {
                return p;
            }
        }
        return players.isEmpty() ? null : players.get(0);
    }

    static CommandResult getPlayers(MinecraftServer server, Command command) {
        GetPlayersResponse.Builder response = GetPlayersResponse.newBuilder();
        for (ServerPlayer player : server.getPlayerList().getPlayers()) {
            response.addPlayers(EntityMapper.state(player, false));
        }
        return Results.okPlayers(response.build());
    }

    static CommandResult teleport(MinecraftServer server, Command command) {
        TeleportRequest req = command.getTeleport();
        Entity entity = req.getEntityId().isEmpty() ? mainPlayer(server) : EntityMapper.find(server, req.getEntityId());
        if (entity == null) {
            return Results.notFound(req.getEntityId().isEmpty()
                    ? "nenhum jogador conectado"
                    : "entidade não encontrada: " + req.getEntityId());
        }
        ServerLevel targetLevel = req.getWorld().isEmpty()
                ? (ServerLevel) entity.level()
                : Worlds.level(server, req.getWorld());
        if (targetLevel == null) {
            return Results.notFound("mundo desconhecido: " + req.getWorld());
        }
        double x;
        double y;
        double z;
        if (req.hasPosition()) {
            x = req.getPosition().getX();
            y = req.getPosition().getY();
            z = req.getPosition().getZ();
        } else if (!req.getWorld().isEmpty()) {
            com.evmach.modbridge.protocol.v1.Vec3 spawn = Worlds.spawn(targetLevel);
            x = spawn.getX();
            y = spawn.getY();
            z = spawn.getZ();
        } else {
            return Results.invalid("teleport exige position (ou world)");
        }
        if (!Double.isFinite(x) || !Double.isFinite(y) || !Double.isFinite(z)
                || !Level.isInSpawnableBounds(BlockPos.containing(x, y, z))) {
            return Results.invalid("posição fora dos limites do mundo");
        }
        float yaw = entity.getYRot();
        float pitch = entity.getXRot();
        if (req.hasRotation() && !req.getKeepRotation()) {
            yaw = Mth.wrapDegrees(req.getRotation().getYaw());
            pitch = Math.max(-90.0F, Math.min(90.0F, req.getRotation().getPitch()));
        }
        String id = entity.getStringUUID();
        boolean ok = entity.teleportTo(targetLevel, x, y, z, Set.<Relative>of(), yaw, pitch, true);
        if (!ok) {
            return Results.failure("o jogo recusou o teleporte");
        }
        Entity after = EntityMapper.find(server, id);
        if (after == null) {
            after = entity;
        }
        if (!(after instanceof LivingEntity living && living.isFallFlying())) {
            after.setDeltaMovement(after.getDeltaMovement().multiply(1.0, 0.0, 1.0));
            after.setOnGround(true);
        }
        if (after instanceof PathfinderMob mob) {
            mob.getNavigation().stop();
            NpcOrders.clearMovement(mob);
        }
        return Results.ok(Results.reply().setEntity(EntityMapper.state(after, false)).build());
    }
}
