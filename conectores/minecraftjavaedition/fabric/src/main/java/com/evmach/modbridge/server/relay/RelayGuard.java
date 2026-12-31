package com.evmach.modbridge.server.relay;

import java.util.ArrayList;
import java.util.List;
import java.util.UUID;

import com.evmach.modbridge.core.Log;
import com.evmach.modbridge.core.Values;
import com.evmach.modbridge.protocol.v1.Command;
import com.evmach.modbridge.protocol.v1.CommandResult;
import com.evmach.modbridge.protocol.v1.ControlCompanionRequest;
import com.evmach.modbridge.protocol.v1.EntityState;
import com.evmach.modbridge.protocol.v1.GetPerceptionRequest;
import com.evmach.modbridge.protocol.v1.GetPlayersResponse;
import com.evmach.modbridge.protocol.v1.ListCompanionsResponse;
import com.evmach.modbridge.protocol.v1.ListNpcsResponse;
import com.evmach.modbridge.protocol.v1.LookAtRequest;
import com.evmach.modbridge.protocol.v1.ResultCode;
import com.evmach.modbridge.protocol.v1.SetPerceptionParamsRequest;
import com.evmach.modbridge.protocol.v1.SpawnCompanionRequest;
import com.evmach.modbridge.protocol.v1.SpawnEntityRequest;
import com.evmach.modbridge.protocol.v1.TeleportRequest;
import com.evmach.modbridge.relay.RelayGroups;
import com.evmach.modbridge.server.CommandContext;
import com.evmach.modbridge.server.EntityMapper;
import com.evmach.modbridge.server.Results;
import com.evmach.modbridge.server.ServerCommandRouter;
import com.evmach.modbridge.server.Worlds;

import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.resources.Identifier;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.EntitySpawnReason;
import net.minecraft.world.entity.EntityType;
import net.minecraft.world.entity.Mob;
import net.minecraft.world.entity.player.Player;

/**
 * Autoriza e executa um comando vindo pelo relé (CONTRACTS.md §13.4/§13.5): grupo de permissão,
 * dono da entidade, limites por jogador e escopo de leitura. Reescreve os "padrões" que no link
 * servidor significam "jogador principal" para o próprio jogador. Só na thread do servidor.
 */
final class RelayGuard {
    /** Sem o grupo {@code world}, spawns só a até esta distância do jogador, no mundo dele. */
    static final double SPAWN_RADIUS_M = 64.0;

    private RelayGuard() {
    }

    /** Contexto de uma execução. */
    private record Ctx(MinecraftServer server, RelaySession session, RelayConfig config, ServerPlayer player,
            UUID me, boolean readAll) {
        boolean has(String group) {
            return session.has(group);
        }
    }

    static CommandResult execute(MinecraftServer server, RelaySession session, RelayConfig config, Command command) {
        ServerPlayer player = session.player;
        Ctx c = new Ctx(server, session, config, player, session.playerId, config.readAll(session.groups));
        Command.OpCase op = command.getOpCase();
        return switch (op) {
            case SET_MOVEMENT, LOOK, JUMP, USE_ITEM, ATTACK, CHAT, GET_INVENTORY, SELECT_SLOT, SWAP_HANDS ->
                    Results.unsupported("operação do lado cliente não passa pelo relé: " + op);
            case GET_PLAYERS, LIST_NPCS, LIST_COMPANIONS -> filterList(c, dispatch(c, command));
            case GET_WORLD -> dispatch(c, command);
            // Protocolo 1.8: ler blocos é consulta (como get_world); mundo vazio = o do jogador da sessão.
            case GET_BLOCKS -> CommandContext.run(c.player(), null, () -> dispatch(c, command));
            // Complemento do 1.9: objetos por perto também é consulta (mundo/centro vazios = os do jogador da sessão).
            case GET_OBJECTS -> CommandContext.run(c.player(), null, () -> dispatch(c, command));
            case GET_NPC -> getNpc(c, command);
            case TELEPORT -> teleport(c, command);
            case SET_TIME, SET_WEATHER, SET_BLOCK -> c.has(RelayGroups.WORLD) ? dispatch(c, command)
                    : deny(c, op, RelayGroups.WORLD);
            case SPAWN_ENTITY -> spawnEntity(c, command);
            case DESPAWN -> despawn(c, command);
            case MOVE_TO -> controlNpc(c, command, command.getMoveTo().getNpcId(), null);
            case FOLLOW -> controlNpc(c, command, command.getFollow().getNpcId(),
                    command.getFollow().getStop() ? null : command.getFollow().getTargetId());
            case ATTACK_TARGET -> controlNpc(c, command, command.getAttackTarget().getNpcId(),
                    command.getAttackTarget().getTargetId());
            case LOOK_AT -> {
                LookAtRequest req = command.getLookAt();
                yield controlNpc(c, command, req.getNpcId(),
                        req.getTargetCase() == LookAtRequest.TargetCase.ENTITY_ID ? req.getEntityId() : null);
            }
            case PLAY_ANIMATION -> controlNpc(c, command, command.getPlayAnimation().getNpcId(), null);
            case SAY -> controlNpc(c, command, command.getSay().getNpcId(), null);
            case SPAWN_COMPANION -> spawnCompanion(c, command);
            case CONTROL_COMPANION -> controlCompanion(c, command);
            case DESPAWN_COMPANION -> despawnCompanion(c, command);
            case GET_COMPANION_INVENTORY -> getCompanionInventory(c, command);
            case GET_PERCEPTION -> getPerception(c, command);
            case SET_PERCEPTION_PARAMS -> setPerceptionParams(c, command);
            case PLAYER_TASK -> playerTask(c, command);
            default -> Results.unsupported("operação não suportada pelo relé: " + op);
        };
    }

    // ---------------------------------------------------------------- piloto automático (protocolo 1.7)

    /**
     * {@code player_task} do lado servidor (path, craft, smelt, stop; scan aposentado no 1.8): sempre do PRÓPRIO jogador da sessão — o
     * pedido não tem alvo, então ninguém comanda as tarefas de outro jogador pelo relé. Grupo {@code self} (sempre
     * concedido). As ações do lado cliente (walk, mine_block, place, eat, collect; protocolo 1.9: activate) não passam
     * pelo relé.
     */
    private static CommandResult playerTask(Ctx c, Command command) {
        return switch (command.getPlayerTask().getActionCase()) {
            case WALK, MINE_BLOCK, PLACE, EAT, COLLECT, ACTIVATE ->
                    Results.unsupported("ação do lado cliente não passa pelo relé: "
                            + command.getPlayerTask().getActionCase());
            default -> CommandContext.run(c.player(), null, () -> dispatch(c, command));
        };
    }

    // ---------------------------------------------------------------- leituras

    private static CommandResult getNpc(Ctx c, Command command) {
        String id = command.getGetNpc().getNpcId();
        Entity e = EntityMapper.find(c.server(), id);
        if (e == null || !canRead(c, e)) {
            return Results.notFound("NPC não encontrado: " + id);
        }
        return dispatch(c, command);
    }

    /** Filtra listas pelo escopo de leitura e marca o próprio jogador com a tag "local". */
    private static CommandResult filterList(Ctx c, CommandResult result) {
        if (result.getCode() != ResultCode.RESULT_CODE_OK) {
            return result;
        }
        String me = c.me().toString();
        return switch (result.getPayloadCase()) {
            case PLAYERS -> {
                GetPlayersResponse.Builder out = GetPlayersResponse.newBuilder();
                for (EntityState s : result.getPlayers().getPlayersList()) {
                    if (visible(c, s)) {
                        out.addPlayers(markLocal(s, me));
                    }
                }
                yield result.toBuilder().setPlayers(out).build();
            }
            case NPCS -> {
                ListNpcsResponse.Builder out = ListNpcsResponse.newBuilder();
                for (EntityState s : result.getNpcs().getNpcsList()) {
                    if (visible(c, s)) {
                        out.addNpcs(s);
                    }
                }
                yield result.toBuilder().setNpcs(out).build();
            }
            case COMPANIONS -> {
                ListCompanionsResponse.Builder out = ListCompanionsResponse.newBuilder();
                for (EntityState s : result.getCompanions().getCompanionsList()) {
                    if (visible(c, s)) {
                        out.addCompanions(s);
                    }
                }
                yield result.toBuilder().setCompanions(out).build();
            }
            default -> result;
        };
    }

    private static boolean visible(Ctx c, EntityState s) {
        if (c.readAll()) {
            return true;
        }
        return canRead(c, EntityMapper.find(c.server(), s.getRef().getId()));
    }

    private static EntityState markLocal(EntityState s, String me) {
        boolean isMe = me.equals(s.getRef().getId());
        if (!isMe && !s.getTagsList().contains("local")) {
            return s;
        }
        List<String> tags = new ArrayList<>(s.getTagsList());
        tags.remove("local");
        if (isMe) {
            tags.add("local");
        }
        return s.toBuilder().clearTags().addAllTags(tags).build();
    }

    /** O jogador pode ler a entidade: ele mesmo, uma entidade dele, rastreada por ele, ou leitura total. */
    static boolean canRead(Ctx c, Entity e) {
        if (e == null) {
            return false;
        }
        return c.readAll() || e == c.player() || Ownership.isOwnedBy(e, c.me()) || Tracking.isTrackedBy(e, c.player());
    }

    private static CommandResult getPerception(Ctx c, Command command) {
        GetPerceptionRequest req = command.getGetPerception();
        Command effective = command;
        Entity observer;
        if (req.getObserverId().isEmpty()) {
            observer = c.player();
            effective = command.toBuilder().setGetPerception(req.toBuilder().setObserverId(c.me().toString())).build();
        } else {
            observer = EntityMapper.find(c.server(), req.getObserverId());
            if (observer == null || !canRead(c, observer)) {
                return Results.notFound("observador não encontrado: " + req.getObserverId());
            }
        }
        if (!c.readAll() && observer != c.player() && !Ownership.isOwnedBy(observer, c.me())) {
            return deny(c, command.getOpCase(), RelayGroups.READ_ALL);
        }
        return dispatch(c, effective);
    }

    // ---------------------------------------------------------------- controle

    /** Grupo exigido para controlar a entidade. */
    static String controlGroup(Entity target, UUID me) {
        if (target instanceof Player p) {
            return p.getUUID().equals(me) ? RelayGroups.SELF : RelayGroups.PLAYER_OTHERS;
        }
        if (Ownership.isOwnedBy(target, me)) {
            return EntityMapper.isCompanion(target) ? RelayGroups.COMPANION : RelayGroups.NPC_OWN;
        }
        if (target instanceof Mob) {
            return RelayGroups.NPC_ANY;
        }
        return RelayGroups.WORLD;
    }

    private static CommandResult teleport(Ctx c, Command command) {
        TeleportRequest req = command.getTeleport();
        Command effective = command;
        Entity target;
        if (req.getEntityId().isEmpty()) {
            target = c.player();
            effective = command.toBuilder().setTeleport(req.toBuilder().setEntityId(c.me().toString())).build();
        } else {
            target = EntityMapper.find(c.server(), req.getEntityId());
            if (target == null) {
                return Results.notFound("entidade não encontrada: " + req.getEntityId());
            }
        }
        if (target == c.player() || c.me().equals(target.getUUID())) {
            // Teleportar a si mesmo não é "o próprio personagem" (movimento natural): exige "world".
            return c.has(RelayGroups.WORLD) ? dispatch(c, effective) : deny(c, command.getOpCase(), RelayGroups.WORLD);
        }
        CommandResult denied = checkControl(c, command.getOpCase(), target, "entidade não encontrada: " + req.getEntityId());
        return denied != null ? denied : dispatch(c, effective);
    }

    private static CommandResult controlNpc(Ctx c, Command command, String npcId, String secondaryId) {
        Entity target = EntityMapper.find(c.server(), npcId);
        if (target == null) {
            return Results.notFound("NPC não encontrado: " + npcId);
        }
        CommandResult denied = checkControl(c, command.getOpCase(), target, "NPC não encontrado: " + npcId);
        if (denied != null) {
            return denied;
        }
        CommandResult hidden = checkSecondary(c, secondaryId);
        return hidden != null ? hidden : dispatch(c, command);
    }

    private static CommandResult despawn(Ctx c, Command command) {
        String id = command.getDespawn().getEntityId();
        Entity target = EntityMapper.find(c.server(), id);
        if (target == null || (!canRead(c, target) && !c.has(RelayGroups.WORLD))) {
            return Results.notFound("entidade não encontrada: " + id);
        }
        String need = Ownership.isOwnedBy(target, c.me())
                ? (EntityMapper.isCompanion(target) ? RelayGroups.COMPANION : RelayGroups.NPC_OWN)
                : RelayGroups.WORLD;
        return c.has(need) ? dispatch(c, command) : deny(c, command.getOpCase(), need);
    }

    /**
     * null = pode controlar; senão o resultado de recusa. Entidade que o jogador não enxerga e que ele
     * não pode controlar responde NOT_FOUND (não revela que existe).
     */
    private static CommandResult checkControl(Ctx c, Command.OpCase op, Entity target, String notFound) {
        String need = controlGroup(target, c.me());
        if (c.has(need)) {
            return null;
        }
        return canRead(c, target) ? deny(c, op, need) : Results.notFound(notFound);
    }

    /** Alvo secundário (seguir/atacar/olhar para): precisa ser legível pelo jogador. */
    private static CommandResult checkSecondary(Ctx c, String secondaryId) {
        if (secondaryId == null || secondaryId.isEmpty()) {
            return null;
        }
        Entity second = EntityMapper.find(c.server(), secondaryId);
        if (second == null || !canRead(c, second)) {
            return Results.notFound("alvo não encontrado: " + secondaryId);
        }
        return null;
    }

    // ---------------------------------------------------------------- spawn / companheiro

    private static CommandResult spawnEntity(Ctx c, Command command) {
        SpawnEntityRequest req = command.getSpawnEntity();
        Command.OpCase op = command.getOpCase();
        boolean hasWorld = c.has(RelayGroups.WORLD);
        if (!hasWorld && !c.has(RelayGroups.NPC_OWN)) {
            return deny(c, op, RelayGroups.NPC_OWN);
        }
        Identifier id = Identifier.tryParse(req.getType().trim());
        if (id == null || !BuiltInRegistries.ENTITY_TYPE.containsKey(id)) {
            return dispatch(c, command); // o handler responde o erro (tipo inválido/desconhecido)
        }
        EntityType<?> type = BuiltInRegistries.ENTITY_TYPE.getValue(id);
        if (EntityMapper.COMPANION_TYPE.equals(id.toString()) && !hasWorld) {
            return Results.invalid("use spawn_companion para criar companheiros pelo relé");
        }
        ServerLevel level = Worlds.level(c.server(), req.getWorld());
        if (level == null) {
            return dispatch(c, command); // mundo desconhecido: o handler responde NOT_FOUND
        }
        boolean mob = isMobType(type, level);
        if (!mob && !hasWorld) {
            return deny(c, op, RelayGroups.WORLD);
        }
        Command effective = command;
        if (!hasWorld) {
            ServerLevel playerLevel = c.player().level();
            if (!req.getWorld().isEmpty() && level != playerLevel) {
                return deny(c, op, RelayGroups.WORLD);
            }
            SpawnEntityRequest.Builder b = req.toBuilder().setWorld(Worlds.id(playerLevel));
            if (!req.hasPosition()) {
                b.setPosition(EntityMapper.fromVec3(c.player().position()));
            } else if (EntityMapper.toVec3(req.getPosition()).distanceTo(c.player().position()) > SPAWN_RADIUS_M) {
                return denyMessage(c, op, RelayGroups.WORLD,
                        "sem permissão: world (spawn a mais de " + (int) SPAWN_RADIUS_M + " m do jogador)");
            }
            int max = c.config().maxNpcsPerPlayer;
            if (max >= 0 && Ownership.countNpcs(c.server(), c.me()) >= max) {
                return limitReached(c, op, "limite de NPCs por jogador atingido (" + max + ")");
            }
            effective = command.toBuilder().setSpawnEntity(b).build();
        }
        CommandResult result = dispatch(c, effective);
        if (mob && result.getCode() == ResultCode.RESULT_CODE_OK && result.hasEntity()) {
            Entity spawned = EntityMapper.find(c.server(), result.getEntity().getRef().getId());
            if (spawned != null) {
                Ownership.tagOwner(spawned, c.me());
                RelayServer.markOwnedDirty();
            }
        }
        return result;
    }

    /** true se o tipo cria um Mob (NPC). Cria uma instância descartável, sem adicionar ao mundo. */
    private static boolean isMobType(EntityType<?> type, ServerLevel level) {
        try {
            Entity probe = type.create(level, EntitySpawnReason.COMMAND);
            return probe instanceof Mob && !(probe instanceof Player);
        } catch (RuntimeException e) {
            return false;
        }
    }

    private static CommandResult spawnCompanion(Ctx c, Command command) {
        SpawnCompanionRequest req = command.getSpawnCompanion();
        Command.OpCase op = command.getOpCase();
        if (!c.has(RelayGroups.COMPANION)) {
            return deny(c, op, RelayGroups.COMPANION);
        }
        boolean hasWorld = c.has(RelayGroups.WORLD);
        UUID owner = c.me();
        if (!req.getOwnerId().isEmpty()) {
            Entity o = EntityMapper.find(c.server(), req.getOwnerId());
            if (o == null) {
                return Results.notFound("dono não encontrado: " + req.getOwnerId());
            }
            if (!o.getUUID().equals(c.me()) && !hasWorld) {
                return denyMessage(c, op, RelayGroups.WORLD, "sem permissão: world (companheiro para outro dono)");
            }
            owner = o.getUUID();
        }
        SpawnCompanionRequest.Builder b = req.toBuilder().setOwnerId(owner.toString());
        if (!hasWorld) {
            String world = Values.asString(req.getExtraMap().get("world"));
            if (!world.isEmpty()) {
                ServerLevel target = Worlds.level(c.server(), world);
                if (target != c.player().level()) {
                    return denyMessage(c, op, RelayGroups.WORLD, "sem permissão: world (companheiro em outro mundo)");
                }
            }
            if (req.hasPosition()
                    && EntityMapper.toVec3(req.getPosition()).distanceTo(c.player().position()) > SPAWN_RADIUS_M) {
                return denyMessage(c, op, RelayGroups.WORLD,
                        "sem permissão: world (spawn a mais de " + (int) SPAWN_RADIUS_M + " m do jogador)");
            }
            int max = c.config().maxCompanionsPerPlayer;
            if (max >= 0 && Ownership.countCompanions(c.server(), c.me()) >= max) {
                return limitReached(c, op, "limite de companheiros por jogador atingido (" + max + ")");
            }
        }
        CommandResult result = dispatch(c, command.toBuilder().setSpawnCompanion(b).build());
        if (result.getCode() == ResultCode.RESULT_CODE_OK) {
            RelayServer.markOwnedDirty();
        }
        return result;
    }

    private static CommandResult controlCompanion(Ctx c, Command command) {
        ControlCompanionRequest req = command.getControlCompanion();
        Entity target = EntityMapper.find(c.server(), req.getCompanionId());
        if (target == null || !EntityMapper.isCompanion(target)) {
            return Results.notFound("companheiro não encontrado: " + req.getCompanionId());
        }
        // Toda ação (inclusive o rename do protocolo 1.5): o próprio companheiro pede companion; o alheio, npc.any.
        boolean owned = Ownership.isOwnedBy(target, c.me());
        String need = owned ? RelayGroups.COMPANION : RelayGroups.NPC_ANY;
        if (!c.has(need)) {
            return canRead(c, target) ? deny(c, command.getOpCase(), need)
                    : Results.notFound("companheiro não encontrado: " + req.getCompanionId());
        }
        if (req.getActionCase() == ControlCompanionRequest.ActionCase.VOICE) {
            // Protocolo 1.10: só a voz do próprio companheiro, nunca a de um alheio (nem com npc.any).
            if (!owned) {
                return denyMessage(c, command.getOpCase(), RelayGroups.COMPANION_VOICE,
                        "sem permissão: companion.voice (só o próprio companheiro)");
            }
            if (!c.has(RelayGroups.COMPANION_VOICE)) {
                return deny(c, command.getOpCase(), RelayGroups.COMPANION_VOICE);
            }
        }
        if (touchesTerrain(req.getActionCase())) {
            // Protocolo 1.4: minerar mexe no mundo. Precisa de companion.mine; companheiro alheio, também world.
            // Protocolo 1.6: o mesmo vale para craft e place (colocam blocos); protocolo 1.8: break_block. As
            // aposentadas (mine, explore, obtain, staircase) continuam classificadas assim, por garantia.
            if (!c.has(RelayGroups.COMPANION_MINE)) {
                return deny(c, command.getOpCase(), RelayGroups.COMPANION_MINE);
            }
            if (!owned && !c.has(RelayGroups.WORLD)) {
                return deny(c, command.getOpCase(), RelayGroups.WORLD);
            }
        }
        String secondary = switch (req.getActionCase()) {
            case FOLLOW -> req.getFollow().getTargetId();
            case ATTACK -> req.getAttack().getTargetId();
            case PICK_UP -> req.getPickUp().getEntityId();
            case GIVE -> req.getGive().getTargetId();
            case LOOK_AT -> req.getLookAt().getTargetCase() == com.evmach.modbridge.protocol.v1.CompanionLookAt.TargetCase.ENTITY_ID
                    ? req.getLookAt().getEntityId() : null;
            // Protocolo 1.9: interact com uma entidade (com position/vazio, só blocos: como o clique de um jogador).
            case INTERACT -> req.getInteract().getEntityId().isEmpty() ? null : req.getInteract().getEntityId();
            default -> null;
        };
        CommandResult hidden = checkSecondary(c, secondary);
        return hidden != null ? hidden : dispatch(c, command);
    }

    /**
     * Ações do companheiro que quebram/colocam blocos (permissão de mineração, companionMine). walk (protocolo 1.8) é
     * só controle (companion).
     */
    private static boolean touchesTerrain(ControlCompanionRequest.ActionCase action) {
        return switch (action) {
            case BREAK_BLOCK, CRAFT, PLACE, MINE, EXPLORE, OBTAIN, STAIRCASE -> true;
            default -> false;
        };
    }

    /** Protocolo 1.4: leitura do que o companheiro carrega (como get_npc: precisa enxergá-lo). */
    private static CommandResult getCompanionInventory(Ctx c, Command command) {
        String id = command.getGetCompanionInventory().getCompanionId();
        Entity target = EntityMapper.find(c.server(), id);
        if (target == null || !EntityMapper.isCompanion(target) || !canRead(c, target)) {
            return Results.notFound("companheiro não encontrado: " + id);
        }
        return dispatch(c, command);
    }

    private static CommandResult despawnCompanion(Ctx c, Command command) {
        String id = command.getDespawnCompanion().getCompanionId();
        Entity target = EntityMapper.find(c.server(), id);
        if (target == null || !EntityMapper.isCompanion(target)
                || (!canRead(c, target) && !c.has(RelayGroups.WORLD))) {
            return Results.notFound("companheiro não encontrado: " + id);
        }
        String need = Ownership.isOwnedBy(target, c.me()) ? RelayGroups.COMPANION : RelayGroups.WORLD;
        if (!c.has(need)) {
            return deny(c, command.getOpCase(), need);
        }
        CommandResult result = dispatch(c, command);
        if (result.getCode() == ResultCode.RESULT_CODE_OK) {
            RelayServer.markOwnedDirty();
        }
        return result;
    }

    private static CommandResult setPerceptionParams(Ctx c, Command command) {
        SetPerceptionParamsRequest req = command.getSetPerceptionParams();
        Command.OpCase op = command.getOpCase();
        if (req.getObserverId().isEmpty()) {
            // Parâmetros padrão de todos os observadores do servidor.
            return c.has(RelayGroups.WORLD) ? dispatch(c, command) : deny(c, op, RelayGroups.WORLD);
        }
        Entity observer = EntityMapper.find(c.server(), req.getObserverId());
        if (observer == null || !canRead(c, observer)) {
            return Results.notFound("observador não encontrado: " + req.getObserverId());
        }
        String need = observer == c.player() || Ownership.isOwnedBy(observer, c.me())
                ? controlGroup(observer, c.me())
                : RelayGroups.WORLD;
        return c.has(need) ? dispatch(c, command) : deny(c, op, need);
    }

    // ---------------------------------------------------------------- utilitários

    private static CommandResult dispatch(Ctx c, Command command) {
        return ServerCommandRouter.dispatch(c.server(), command);
    }

    private static CommandResult deny(Ctx c, Command.OpCase op, String group) {
        return denyMessage(c, op, group, "sem permissão: " + group);
    }

    private static CommandResult denyMessage(Ctx c, Command.OpCase op, String group, String message) {
        Log.infoRateLimited("relay-deny:" + c.me() + ":" + op + ":" + group, 1000L,
                "relé: {} recusado em {} — {}", c.session(), op, message);
        return Results.unsupported(message);
    }

    private static CommandResult limitReached(Ctx c, Command.OpCase op, String message) {
        Log.infoRateLimited("relay-limit:" + c.me() + ":" + op, 1000L, "relé: {} recusado em {} — {}",
                c.session(), op, message);
        return Results.unavailable(message);
    }
}
