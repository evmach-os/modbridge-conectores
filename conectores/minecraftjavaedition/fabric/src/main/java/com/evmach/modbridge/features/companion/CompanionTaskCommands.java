package com.evmach.modbridge.features.companion;

import com.evmach.modbridge.features.util.ProtoValues;
import com.evmach.modbridge.protocol.v1.CommandReply;
import com.evmach.modbridge.protocol.v1.CommandResult;
import com.evmach.modbridge.protocol.v1.CompanionBreakBlock;
import com.evmach.modbridge.core.Capabilities;
import com.evmach.modbridge.protocol.v1.CompanionCraft;
import com.evmach.modbridge.protocol.v1.CompanionInteract;
import com.evmach.modbridge.protocol.v1.CompanionPlace;
import com.evmach.modbridge.protocol.v1.CompanionWalk;
import com.evmach.modbridge.protocol.v1.ControlCompanionRequest;
import com.evmach.modbridge.protocol.v1.Value;
import com.evmach.modbridge.server.EntityMapper;
import com.evmach.modbridge.server.Interactables;
import com.evmach.modbridge.server.Results;
import com.evmach.modbridge.server.WorldObjects;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.item.BlockItem;
import net.minecraft.world.item.Item;
import net.minecraft.world.phys.Vec3;

/**
 * Ações longas do companheiro no {@code control_companion}: craft e place (protocolo 1.6), as primitivas
 * break_block e walk (protocolo 1.8) e interact (protocolo 1.9). Valida o pedido, começa a tarefa no controlador (ação principal) e responde na
 * hora ("accepted"); o fim chega pelo {@code companion.action_finished} e o andamento por
 * {@code companion.task_progress}. As macros mine, explore, obtain e staircase foram aposentadas no protocolo 1.8
 * (UNSUPPORTED): decidir onde cavar e o que procurar é do host.
 */
final class CompanionTaskCommands {
    private CompanionTaskCommands() {
    }

    /** Nome da ação no protocolo para o caso do oneof. */
    static String actionName(ControlCompanionRequest.ActionCase c) {
        return switch (c) {
            case CRAFT -> "craft";
            case PLACE -> "place";
            case BREAK_BLOCK -> "break_block";
            case WALK -> "walk";
            case INTERACT -> "interact";
            default -> "";
        };
    }

    /** Resposta das ações aposentadas no protocolo 1.8 (defensiva: o bridge já as recusa). */
    static CommandResult retired(ControlCompanionRequest.ActionCase c) {
        String use = switch (c) {
            case MINE -> "use get_blocks + break_block";
            case EXPLORE -> "use get_blocks + walk (a busca é do host)";
            case OBTAIN -> "use get_blocks + walk + break_block + craft";
            case STAIRCASE -> "use break_block + walk (o formato do túnel é do host)";
            default -> "use as primitivas";
        };
        return Results.unsupported("ação aposentada no protocolo 1.8: " + use);
    }

    /** Começa a ação; null se aceitou (dados em {@code reply}), senão o erro a responder. */
    static CommandResult control(ServerLevel level, CompanionEntity companion, ControlCompanionRequest req,
                                 CommandReply.Builder reply) {
        CompanionController ctl = companion.controller();
        switch (req.getActionCase()) {
            case CRAFT -> {
                CompanionCraft a = req.getCraft();
                Item item = CompanionWork.item(a.getItem());
                if (item == null) {
                    return Results.invalid("craft.item: unknown item '" + a.getItem() + "'");
                }
                if (CompanionSmeltTask.isFurnace(a.getStation())) {
                    int smelt = a.getCount() <= 0 ? 1 : Math.min(a.getCount(), CompanionCraftTask.MAX_COUNT);
                    ctl.startTask(CompanionController.Action.CRAFT, new CompanionSmeltTask(companion, ctl, item, smelt));
                    reply.putData("item", ProtoValues.str(CompanionWork.id(item)))
                            .putData("count", ProtoValues.integer(smelt))
                            .putData("station", ProtoValues.str("furnace"));
                    return null;
                }
                if (CompanionCrafting.recipesFor(level, item).isEmpty()) {
                    return Results.invalid("no crafting recipe makes " + CompanionWork.id(item));
                }
                int count = a.getCount() <= 0 ? 1 : Math.min(a.getCount(), CompanionCraftTask.MAX_COUNT);
                if (!WorldObjects.craftStationOk(level, a.getStation())) {
                    // Complemento do 1.9: só a mesa de trabalho fabrica; outra estação → falha no_station.
                    Map<String, Value> data = new LinkedHashMap<>();
                    data.put("item", ProtoValues.str(CompanionWork.id(item)));
                    data.put("station", ProtoValues.str(a.getStation().trim()));
                    CompanionEvents.actionFinished(companion, "craft", false, "no_station", data);
                    reply.setMessage("craft recusado: no_station")
                            .putData("accepted", ProtoValues.bool(false))
                            .putData("reason", ProtoValues.str("no_station"));
                    return null;
                }
                ctl.startTask(CompanionController.Action.CRAFT, new CompanionCraftTask(companion, ctl, item, count));
                reply.putData("item", ProtoValues.str(CompanionWork.id(item)))
                        .putData("count", ProtoValues.integer(count));
            }
            case PLACE -> {
                CompanionPlace a = req.getPlace();
                Item item = CompanionWork.item(a.getBlock());
                if (!(item instanceof BlockItem)) {
                    return Results.invalid("place.block must be a block item: '" + a.getBlock() + "'");
                }
                if (!companion.hasItem(item)) {
                    return Results.invalid("the companion does not carry " + CompanionWork.id(item));
                }
                String rawFace = a.getFace().trim().toLowerCase(Locale.ROOT);
                Direction face = rawFace.isEmpty() ? null : Direction.byName(rawFace);
                if (!rawFace.isEmpty() && face == null) {
                    return Results.invalid("place.face inválida: '" + a.getFace()
                            + "' (use up, down, north, south, east, west ou vazio)");
                }
                Vec3 pos = a.hasPosition() ? EntityMapper.toVec3(a.getPosition()) : null;
                if (pos != null && !finite(pos)) {
                    return Results.invalid("place.position com valores não finitos");
                }
                ctl.startTask(CompanionController.Action.PLACE,
                        new CompanionPlaceTask(companion, ctl, item, pos, a.getPickUpAfter(), pos == null ? null : face));
                reply.putData("block", ProtoValues.str(CompanionWork.id(item)))
                        .putData("pick_up_after", ProtoValues.bool(a.getPickUpAfter()));
                if (face != null) {
                    reply.putData("face", ProtoValues.str(face.getSerializedName()));
                }
            }
            case BREAK_BLOCK -> {
                CompanionBreakBlock a = req.getBreakBlock();
                if (!a.hasPosition()) {
                    return Results.invalid("break_block.position is required");
                }
                Vec3 p = EntityMapper.toVec3(a.getPosition());
                if (!finite(p)) {
                    return Results.invalid("break_block.position com valores não finitos");
                }
                BlockPos pos = BlockPos.containing(p);
                if (level.isOutsideBuildHeight(pos) || !level.isLoaded(pos)) {
                    return Results.invalid("break_block.position fora do mundo ou não carregada: " + pos.toShortString());
                }
                if (level.getBlockState(pos).isAir()) {
                    return Results.notFound("no block at " + pos.toShortString());
                }
                ctl.startTask(CompanionController.Action.BREAK_BLOCK, new CompanionBreakTask(companion, ctl, pos, a.getCollect(),
                        a.getAnyTool(), a.getAllowBuilding()));
                reply.putData("block", ProtoValues.str(CompanionWork.id(level.getBlockState(pos).getBlock())))
                        .putData("position", ProtoValues.vec3(new Vec3(pos.getX(), pos.getY(), pos.getZ())))
                        .putData("collect", ProtoValues.bool(a.getCollect()));
            }
            case WALK -> {
                CompanionWalk a = req.getWalk();
                if (a.getPointsCount() == 0) {
                    return Results.invalid("walk.points is required (at least one point)");
                }
                if (a.getPointsCount() > CompanionWalkTask.MAX_POINTS) {
                    return Results.invalid("walk.points: at most " + CompanionWalkTask.MAX_POINTS + " points");
                }
                List<Vec3> points = new ArrayList<>(a.getPointsCount());
                for (com.evmach.modbridge.protocol.v1.Vec3 v : a.getPointsList()) {
                    Vec3 p = EntityMapper.toVec3(v);
                    if (!finite(p)) {
                        return Results.invalid("walk.points com valores não finitos");
                    }
                    points.add(p);
                }
                if (!Double.isFinite(a.getArriveM()) || a.getArriveM() < 0.0) {
                    return Results.invalid("walk.arrive_m deve ser >= 0");
                }
                if (!Double.isFinite(a.getSpeed()) || a.getSpeed() < 0.0) {
                    return Results.invalid("walk.speed deve ser >= 0");
                }
                double speed = a.getSpeed() <= 0.0 ? 1.0 : Math.min(a.getSpeed(), 3.0);
                CompanionWalkTask task = new CompanionWalkTask(companion, ctl, points, a.getArriveM(), speed);
                ctl.startTask(CompanionController.Action.WALK, task);
                reply.putData("points", ProtoValues.integer(points.size()))
                        .putData("speed", ProtoValues.num(speed));
            }
            case INTERACT -> {
                return interact(level, companion, req.getInteract(), reply);
            }
            case MINE, EXPLORE, OBTAIN, STAIRCASE -> {
                return retired(req.getActionCase());
            }
            default -> {
                return Results.invalid("not a companion task action");
            }
        }
        return null;
    }

    /**
     * interact (protocolo 1.9): resolve o alvo na hora ({@code entity_id}, senão {@code position}, senão o objeto mais
     * perto à frente). Alvo que não dá para usar → resposta OK com {@code accepted = false} e {@code reason}
     * ({@code not_found}, {@code too_far}) e o {@code companion.action_finished} da falha, sem interromper a ação em
     * andamento; senão começa a tarefa ({@code accepted = true}, {@code kind}, {@code target}).
     */
    private static CommandResult interact(ServerLevel level, CompanionEntity companion, CompanionInteract a,
                                          CommandReply.Builder reply) {
        CompanionInteractTask.Target target;
        // Complemento do 1.9: o id "block:x,y,z" do World.GetObjects vale como a posição do bloco.
        BlockPos byId = Interactables.parseBlockId(a.getEntityId());
        if (byId != null) {
            String kind = level.isOutsideBuildHeight(byId) || !level.isLoaded(byId) ? null
                    : Interactables.kindOf(level, byId, level.getBlockState(byId));
            target = kind == null ? null : new CompanionInteractTask.Target(byId, null, kind);
        } else if (!a.getEntityId().isEmpty()) {
            Entity e = EntityMapper.find(level.getServer(), a.getEntityId());
            target = e == null || e == companion || e.level() != companion.level() ? null
                    : new CompanionInteractTask.Target(null, e, Interactables.kindOf(e));
        } else if (a.hasPosition()) {
            Vec3 p = EntityMapper.toVec3(a.getPosition());
            if (!finite(p)) {
                return Results.invalid("interact.position com valores não finitos");
            }
            BlockPos pos = BlockPos.containing(p);
            String kind = level.isOutsideBuildHeight(pos) || !level.isLoaded(pos) ? null
                    : Interactables.kindOf(level, pos, level.getBlockState(pos));
            target = kind == null ? null : new CompanionInteractTask.Target(pos, null, kind);
        } else {
            target = CompanionInteractTask.nearestInFront(level, companion);
        }
        String refused = null;
        if (target == null) {
            refused = "not_found";
        } else {
            Vec3 at = target.entity() != null ? target.entity().position() : Vec3.atCenterOf(target.pos());
            if (at.distanceTo(companion.position()) > Capabilities.COMPANION_INTERACT_MAX_DISTANCE) {
                refused = "too_far";
            }
        }
        if (refused != null) {
            Map<String, Value> data = new LinkedHashMap<>();
            if (target != null) {
                data.put("kind", ProtoValues.str(target.kind()));
            }
            CompanionEvents.actionFinished(companion, "interact", false, refused, data);
            reply.setMessage("interact recusado: " + refused)
                    .putData("accepted", ProtoValues.bool(false))
                    .putData("reason", ProtoValues.str(refused));
            return null;
        }
        companion.controller().startTask(CompanionController.Action.INTERACT,
                new CompanionInteractTask(companion, companion.controller(), target));
        reply.putData("accepted", ProtoValues.bool(true))
                .putData("kind", ProtoValues.str(target.kind()));
        if (target.entity() != null) {
            reply.putData("target", ProtoValues.str(EntityMapper.ref(target.entity()).getId()));
        } else {
            BlockPos p = target.pos();
            reply.putData("target", ProtoValues.vec3(new Vec3(p.getX(), p.getY(), p.getZ())));
        }
        return null;
    }

    private static boolean finite(Vec3 v) {
        return Double.isFinite(v.x) && Double.isFinite(v.y) && Double.isFinite(v.z);
    }
}
