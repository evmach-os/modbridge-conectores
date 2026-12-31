package com.evmach.modbridge.server.handlers;

import java.util.ArrayList;
import java.util.Comparator;
import java.util.List;
import java.util.Locale;

import com.evmach.modbridge.core.Values;
import com.evmach.modbridge.protocol.v1.AttackTargetRequest;
import com.evmach.modbridge.protocol.v1.Command;
import com.evmach.modbridge.protocol.v1.CommandResult;
import com.evmach.modbridge.protocol.v1.FollowRequest;
import com.evmach.modbridge.protocol.v1.GetNpcRequest;
import com.evmach.modbridge.protocol.v1.ListNpcsRequest;
import com.evmach.modbridge.protocol.v1.ListNpcsResponse;
import com.evmach.modbridge.protocol.v1.LookAtRequest;
import com.evmach.modbridge.protocol.v1.MoveToRequest;
import com.evmach.modbridge.protocol.v1.PlayAnimationRequest;
import com.evmach.modbridge.protocol.v1.SayRequest;
import com.evmach.modbridge.server.Animations;
import com.evmach.modbridge.server.EntityMapper;
import com.evmach.modbridge.server.NpcOrders;
import com.evmach.modbridge.server.Results;
import com.evmach.modbridge.server.ServerCommandRouter;

import net.minecraft.network.chat.Component;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.LivingEntity;
import net.minecraft.world.entity.Mob;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.phys.Vec3;

/** list_npcs, get_npc, move_to, follow, attack_target, look_at, play_animation, say (lado servidor). */
public final class NpcHandlers {
    /** Raio padrão de quem ouve um "say" (metros). */
    public static final double DEFAULT_SAY_RADIUS = 32.0;

    private NpcHandlers() {
    }

    public static void register() {
        ServerCommandRouter.registerDefault(Command.OpCase.LIST_NPCS, NpcHandlers::listNpcs);
        ServerCommandRouter.registerDefault(Command.OpCase.GET_NPC, NpcHandlers::getNpc);
        ServerCommandRouter.registerDefault(Command.OpCase.MOVE_TO, NpcHandlers::moveTo);
        ServerCommandRouter.registerDefault(Command.OpCase.FOLLOW, NpcHandlers::follow);
        ServerCommandRouter.registerDefault(Command.OpCase.ATTACK_TARGET, NpcHandlers::attackTarget);
        ServerCommandRouter.registerDefault(Command.OpCase.LOOK_AT, NpcHandlers::lookAt);
        ServerCommandRouter.registerDefault(Command.OpCase.PLAY_ANIMATION, NpcHandlers::playAnimation);
        ServerCommandRouter.registerDefault(Command.OpCase.SAY, NpcHandlers::say);
    }

    static CommandResult listNpcs(MinecraftServer server, Command command) {
        ListNpcsRequest req = command.getListNpcs();
        String typeFilter = normalizeType(req.getType());
        boolean near = req.getRadiusM() > 0.0;
        Vec3 center = req.hasNear() ? EntityMapper.toVec3(req.getNear()) : Vec3.ZERO;
        double radiusSq = req.getRadiusM() * req.getRadiusM();

        List<Mob> found = new ArrayList<>();
        for (ServerLevel level : server.getAllLevels()) {
            for (Entity e : level.getAllEntities()) {
                if (!(e instanceof Mob mob) || !EntityMapper.isNpc(e) || !e.isAlive()) {
                    continue;
                }
                if (typeFilter != null && !typeFilter.equals(EntityMapper.typeId(e))) {
                    continue;
                }
                if (near && e.position().distanceToSqr(center) > radiusSq) {
                    continue;
                }
                found.add(mob);
            }
        }
        if (near) {
            found.sort(Comparator.comparingDouble(m -> m.position().distanceToSqr(center)));
        }
        int limit = req.getLimit() > 0 ? req.getLimit() : Integer.MAX_VALUE;
        ListNpcsResponse.Builder response = ListNpcsResponse.newBuilder();
        for (Mob mob : found) {
            if (response.getNpcsCount() >= limit) {
                break;
            }
            response.addNpcs(EntityMapper.state(mob, req.getIncludeGoals()));
        }
        return Results.okNpcs(response.build());
    }

    static CommandResult getNpc(MinecraftServer server, Command command) {
        GetNpcRequest req = command.getGetNpc();
        Entity entity = EntityMapper.find(server, req.getNpcId());
        if (entity == null) {
            return Results.notFound("NPC não encontrado: " + req.getNpcId());
        }
        return Results.ok(EntityMapper.state(entity, true));
    }

    static CommandResult moveTo(MinecraftServer server, Command command) {
        MoveToRequest req = command.getMoveTo();
        Entity entity = EntityMapper.find(server, req.getNpcId());
        if (entity == null) {
            return Results.notFound("NPC não encontrado: " + req.getNpcId());
        }
        if (!(entity instanceof Mob mob)) {
            return Results.invalid("a entidade não é um NPC com navegação: " + EntityMapper.typeId(entity));
        }
        if (!req.hasPosition()) {
            return Results.invalid("move_to exige position");
        }
        double speed = req.getSpeed() > 0.0 ? req.getSpeed() : 1.0;
        boolean pathFound = NpcOrders.moveTo(server, mob, EntityMapper.toVec3(req.getPosition()), speed,
                req.getStopDistanceM());
        return Results.ok(Results.reply()
                .setMessage(pathFound ? "" : "nenhum caminho encontrado (ainda tentando)")
                .putData("path_found", Values.of(pathFound))
                .build());
    }

    static CommandResult follow(MinecraftServer server, Command command) {
        FollowRequest req = command.getFollow();
        Entity entity = EntityMapper.find(server, req.getNpcId());
        if (entity == null) {
            return Results.notFound("NPC não encontrado: " + req.getNpcId());
        }
        if (!(entity instanceof Mob mob)) {
            return Results.invalid("a entidade não é um NPC com navegação: " + EntityMapper.typeId(entity));
        }
        if (req.getStop()) {
            boolean was = NpcOrders.stopFollow(mob);
            return Results.ok(Results.reply().putData("was_following", Values.of(was)).build());
        }
        Entity target = EntityMapper.find(server, req.getTargetId());
        if (target == null) {
            return Results.notFound("alvo não encontrado: " + req.getTargetId());
        }
        if (target == entity) {
            return Results.invalid("um NPC não pode seguir a si mesmo");
        }
        double min = req.getMinDistanceM() > 0.0 ? req.getMinDistanceM() : 2.0;
        double max = Math.max(0.0, req.getMaxDistanceM());
        double speed = req.getSpeed() > 0.0 ? req.getSpeed() : 1.0;
        boolean pathFound = NpcOrders.follow(server, mob, target, min, max, speed);
        return Results.ok(Results.reply().putData("path_found", Values.of(pathFound)).build());
    }

    static CommandResult attackTarget(MinecraftServer server, Command command) {
        AttackTargetRequest req = command.getAttackTarget();
        Entity entity = EntityMapper.find(server, req.getNpcId());
        if (entity == null) {
            return Results.notFound("NPC não encontrado: " + req.getNpcId());
        }
        if (!(entity instanceof Mob mob)) {
            return Results.invalid("a entidade não é um NPC: " + EntityMapper.typeId(entity));
        }
        if (req.getTargetId().isEmpty()) {
            mob.setTarget(null);
            return Results.ok(Results.reply().putData("cleared", Values.of(true)).build());
        }
        Entity target = EntityMapper.find(server, req.getTargetId());
        if (target == null) {
            return Results.notFound("alvo não encontrado: " + req.getTargetId());
        }
        if (!(target instanceof LivingEntity living)) {
            return Results.invalid("o alvo não é uma entidade viva: " + EntityMapper.typeId(target));
        }
        if (target == entity) {
            return Results.invalid("um NPC não pode atacar a si mesmo");
        }
        mob.setTarget(living);
        boolean accepted = mob.getTarget() == living;
        return Results.ok(Results.reply()
                .setMessage(accepted ? "" : "o NPC recusou o alvo (alvo inválido para este tipo)")
                .putData("accepted", Values.of(accepted))
                .build());
    }

    static CommandResult lookAt(MinecraftServer server, Command command) {
        LookAtRequest req = command.getLookAt();
        Entity entity = EntityMapper.find(server, req.getNpcId());
        if (entity == null) {
            return Results.notFound("NPC não encontrado: " + req.getNpcId());
        }
        if (!(entity instanceof LivingEntity living) || entity instanceof Player) {
            return Results.invalid("look_at vale para NPCs (para o jogador use Player.Look)");
        }
        switch (req.getTargetCase()) {
            case POSITION:
                NpcOrders.lookAt(server, living, EntityMapper.toVec3(req.getPosition()), null);
                break;
            case ENTITY_ID: {
                Entity target = EntityMapper.find(server, req.getEntityId());
                if (target == null) {
                    return Results.notFound("alvo não encontrado: " + req.getEntityId());
                }
                NpcOrders.lookAt(server, living, null, target);
                break;
            }
            default:
                return Results.invalid("look_at exige position ou entity_id");
        }
        return Results.ok(Results.reply().putData("duration_ms", Values.of(NpcOrders.LOOK_TICKS * 50L)).build());
    }

    static CommandResult playAnimation(MinecraftServer server, Command command) {
        PlayAnimationRequest req = command.getPlayAnimation();
        Entity entity = EntityMapper.find(server, req.getNpcId());
        if (entity == null) {
            return Results.notFound("NPC não encontrado: " + req.getNpcId());
        }
        boolean supported = Animations.play(server, entity, req.getAnimation(), req.getLoop(), req.getDurationMs());
        return Results.ok(Results.reply()
                .setMessage(supported ? "" : "sem efeito visual no Minecraft vanilla; só o nome foi registrado")
                .putData("supported", Values.of(supported))
                .putData("animation", Values.of(Animations.current(entity)))
                .build());
    }

    static CommandResult say(MinecraftServer server, Command command) {
        SayRequest req = command.getSay();
        Entity entity = EntityMapper.find(server, req.getNpcId());
        if (entity == null) {
            return Results.notFound("NPC não encontrado: " + req.getNpcId());
        }
        if (req.getText().isEmpty()) {
            return Results.invalid("say exige text");
        }
        double radius = req.getRadiusM() > 0.0 ? req.getRadiusM() : DEFAULT_SAY_RADIUS;
        int recipients = broadcastSay(entity, req.getText(), radius);
        return Results.ok(Results.reply().putData("recipients", Values.of(recipients)).build());
    }

    /** Manda "&lt;Nome&gt; texto" como mensagem de sistema aos jogadores no raio. Retorna quantos receberam. */
    public static int broadcastSay(Entity speaker, String text, double radius) {
        if (!(speaker.level() instanceof ServerLevel level)) {
            return 0;
        }
        Component message = Component.literal("<" + speaker.getName().getString() + "> " + text);
        double radiusSq = radius * radius;
        int count = 0;
        for (ServerPlayer player : level.players()) {
            if (player.distanceToSqr(speaker) <= radiusSq) {
                player.sendSystemMessage(message);
                count++;
            }
        }
        return count;
    }

    private static String normalizeType(String type) {
        if (type == null || type.isBlank()) {
            return null;
        }
        String t = type.trim().toLowerCase(Locale.ROOT);
        return t.indexOf(':') >= 0 ? t : "minecraft:" + t;
    }
}
