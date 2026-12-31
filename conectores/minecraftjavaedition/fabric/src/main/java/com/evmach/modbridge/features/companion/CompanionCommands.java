package com.evmach.modbridge.features.companion;

import com.evmach.modbridge.features.util.ProtoValues;
import com.evmach.modbridge.protocol.v1.Command;
import com.evmach.modbridge.protocol.v1.CommandReply;
import com.evmach.modbridge.protocol.v1.CommandResult;
import com.evmach.modbridge.core.Capabilities;
import com.evmach.modbridge.protocol.v1.CompanionAppearance;
import com.evmach.modbridge.protocol.v1.CompanionAttack;
import com.evmach.modbridge.protocol.v1.CompanionEquip;
import com.evmach.modbridge.protocol.v1.CompanionFollow;
import com.evmach.modbridge.protocol.v1.CompanionGive;
import com.evmach.modbridge.protocol.v1.CompanionLookAt;
import com.evmach.modbridge.protocol.v1.CompanionMoveTo;
import com.evmach.modbridge.protocol.v1.CompanionPickUp;
import com.evmach.modbridge.protocol.v1.CompanionPlayAnimation;
import com.evmach.modbridge.protocol.v1.CompanionRename;
import com.evmach.modbridge.protocol.v1.CompanionSay;
import com.evmach.modbridge.protocol.v1.CompanionWait;
import com.evmach.modbridge.protocol.v1.ControlCompanionRequest;
import com.evmach.modbridge.protocol.v1.DespawnCompanionRequest;
import com.evmach.modbridge.protocol.v1.EntityState;
import com.evmach.modbridge.protocol.v1.GetCompanionInventoryRequest;
import com.evmach.modbridge.protocol.v1.InventoryState;
import com.evmach.modbridge.protocol.v1.ListCompanionsResponse;
import com.evmach.modbridge.protocol.v1.ResultCode;
import com.evmach.modbridge.protocol.v1.SpawnCompanionRequest;
import com.evmach.modbridge.protocol.v1.Value;
import com.evmach.modbridge.protocol.v1.ValueList;
import com.evmach.modbridge.server.EntityMapper;
import com.evmach.modbridge.server.ItemKinds;
import com.evmach.modbridge.server.Results;
import com.evmach.modbridge.server.ServerCommandRouter;
import com.evmach.modbridge.server.relay.VoiceRelay;
import java.util.ArrayList;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.core.registries.Registries;
import net.minecraft.network.chat.Component;
import net.minecraft.resources.Identifier;
import net.minecraft.resources.ResourceKey;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.EntitySpawnReason;
import net.minecraft.world.entity.EntityType;
import net.minecraft.world.entity.EquipmentSlot;
import net.minecraft.world.entity.LivingEntity;
import net.minecraft.world.entity.item.ItemEntity;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.phys.Vec3;

/**
 * Handlers de spawn_companion, list_companions, control_companion, despawn_companion e (protocolo 1.4)
 * get_companion_inventory. Protocolo 1.9: ações wait, interact e appearance, regra de controle (§22.5: desligado =
 * o jogo segura o companheiro, toda ordem responde UNAVAILABLE com data.cause) e {@code extra.control}/
 * {@code extra.control_cause} no EntityState.
 */
public final class CompanionCommands {
    private static final String DEFAULT_NAME = "Companion";
    /** Protocolo 1.5: tamanho máximo do nome da ação rename, em caracteres. */
    public static final int MAX_NAME_LENGTH = 32;

    private CompanionCommands() {
    }

    public static void register() {
        ServerCommandRouter.register(Command.OpCase.SPAWN_COMPANION, CompanionCommands::spawn);
        ServerCommandRouter.register(Command.OpCase.LIST_COMPANIONS, CompanionCommands::list);
        ServerCommandRouter.register(Command.OpCase.CONTROL_COMPANION, CompanionCommands::control);
        ServerCommandRouter.register(Command.OpCase.DESPAWN_COMPANION, CompanionCommands::despawn);
        ServerCommandRouter.register(Command.OpCase.GET_COMPANION_INVENTORY, CompanionCommands::inventory);
    }

    // ------------------------------------------------------------------ spawn

    private static CommandResult spawn(MinecraftServer server, Command command) {
        SpawnCompanionRequest req = command.getSpawnCompanion();
        EntityType<CompanionEntity> type = CompanionEntities.type();
        if (type == null) {
            return Results.error(ResultCode.RESULT_CODE_UNAVAILABLE, "entity type modbridge:companion is not registered");
        }
        Entity owner;
        if (!req.getOwnerId().isEmpty()) {
            owner = EntityMapper.find(server, req.getOwnerId());
            if (owner == null) {
                return Results.error(ResultCode.RESULT_CODE_NOT_FOUND, "owner not found: " + req.getOwnerId());
            }
        } else {
            List<ServerPlayer> players = server.getPlayerList().getPlayers();
            owner = players.isEmpty() ? null : players.get(0);
        }
        if (owner == null && !req.hasPosition()) {
            return Results.error(ResultCode.RESULT_CODE_INVALID_ARGUMENT, "no owner online; give a position");
        }

        Map<String, Value> extra = req.getExtraMap();
        ServerLevel level;
        String world = ProtoValues.getString(extra, "world", "");
        if (!world.isEmpty()) {
            Identifier worldId = Identifier.tryParse(world);
            level = worldId == null ? null : server.getLevel(ResourceKey.create(Registries.DIMENSION, worldId));
            if (level == null) {
                return Results.error(ResultCode.RESULT_CODE_NOT_FOUND, "world not found: " + world);
            }
        } else if (owner != null && owner.level() instanceof ServerLevel ownerLevel) {
            level = ownerLevel;
        } else {
            level = server.overworld();
        }

        Vec3 pos;
        float yaw;
        if (req.hasPosition()) {
            pos = EntityMapper.toVec3(req.getPosition());
            yaw = owner != null ? owner.getYRot() + 180.0F : 0.0F;
        } else {
            // Ao lado do dono: 1,5 m à direita dele, virado para a mesma direção.
            float ownerYaw = owner.getYRot();
            double rad = Math.toRadians(ownerYaw);
            double rightX = -Math.cos(rad);
            double rightZ = -Math.sin(rad);
            pos = owner.position().add(rightX * 1.5, 0.0, rightZ * 1.5);
            yaw = ownerYaw;
        }

        CompanionEntity companion = type.create(level, EntitySpawnReason.COMMAND);
        if (companion == null) {
            return Results.error(ResultCode.RESULT_CODE_ERROR, "could not create companion");
        }
        companion.snapTo(pos.x, pos.y, pos.z, yaw, 0.0F);
        companion.setYHeadRot(yaw);
        companion.yBodyRot = yaw;
        String name = req.getName().isEmpty() ? DEFAULT_NAME : req.getName();
        companion.setCustomName(Component.literal(name));
        companion.setCustomNameVisible(true);
        if (owner != null) {
            companion.setOwnerId(owner.getUUID());
        }
        companion.setVariant(req.getVariant());
        if (ProtoValues.getBool(extra, "invulnerable", false)) {
            companion.setPermanentlyInvulnerable(true);
        }
        if (!level.addFreshEntity(companion)) {
            return Results.error(ResultCode.RESULT_CODE_ERROR, "the world refused the companion entity");
        }
        if (ProtoValues.getBool(extra, "follow", false) && owner != null) {
            companion.controller().follow(owner, CompanionController.DEFAULT_FOLLOW_MIN, CompanionController.DEFAULT_FOLLOW_MAX, 1.0);
        }
        return Results.ok(state(companion));
    }

    // ------------------------------------------------------------------ list

    private static CommandResult list(MinecraftServer server, Command command) {
        ListCompanionsResponse.Builder out = ListCompanionsResponse.newBuilder();
        for (CompanionEntity c : CompanionRegistry.all(server)) {
            out.addCompanions(state(c));
        }
        return Results.okCompanions(out.build());
    }

    // ------------------------------------------------------------------ despawn

    private static CommandResult despawn(MinecraftServer server, Command command) {
        DespawnCompanionRequest req = command.getDespawnCompanion();
        CompanionEntity companion = findCompanion(server, req.getCompanionId());
        if (companion == null) {
            return Results.error(ResultCode.RESULT_CODE_NOT_FOUND, "companion not found: " + req.getCompanionId());
        }
        EntityState last = state(companion);
        int dropped = 0;
        if (companion.level() instanceof ServerLevel level) {
            companion.controller().stop();
            dropped = companion.dropCarriedItems(level);
        }
        companion.discard();
        return Results.ok(CommandReply.newBuilder()
                .setCode(ResultCode.RESULT_CODE_OK)
                .setMessage("companion removed")
                .putData("dropped_stacks", ProtoValues.integer(dropped))
                .setEntity(last)
                .build());
    }

    // ------------------------------------------------------------------ inventário (protocolo 1.4)

    private static CommandResult inventory(MinecraftServer server, Command command) {
        GetCompanionInventoryRequest req = command.getGetCompanionInventory();
        CompanionEntity companion = findCompanion(server, req.getCompanionId());
        if (companion == null) {
            return Results.error(ResultCode.RESULT_CODE_NOT_FOUND, "companion not found: " + req.getCompanionId());
        }
        return Results.okInventory(inventoryState(companion));
    }

    /**
     * O que o companheiro carrega no formato do inventário do jogador: {@code player} = o companheiro,
     * {@code hotbar} vazio, {@code main_hand}/{@code off_hand} (slot -1), {@code armor} (só a vestida,
     * slot -1, {@code extra.equipment_slot}), {@code backpack} (índices 0-35, só os ocupados) e
     * {@code max_food} 0 (sem fome). Extras: {@code backpack_size}, {@code last_collected}, {@code action}.
     */
    public static InventoryState inventoryState(CompanionEntity c) {
        InventoryState.Builder b = InventoryState.newBuilder()
                .setPlayer(EntityMapper.ref(c))
                .setSelectedSlot(0)
                .setMainHand(ItemKinds.item(c.getMainHandItem(), -1))
                .setOffHand(ItemKinds.item(c.getOffhandItem(), -1))
                .setMaxFood(0);
        for (EquipmentSlot slot : CompanionEntity.ARMOR_SLOTS) {
            ItemStack worn = c.getItemBySlot(slot);
            if (!worn.isEmpty()) {
                b.addArmor(ItemKinds.item(worn, -1).toBuilder()
                        .putExtra("equipment_slot", ProtoValues.str(slot.getSerializedName()))
                        .build());
            }
        }
        for (int i = 0; i < c.getBackpack().getContainerSize(); i++) {
            ItemStack stack = c.getBackpack().getItem(i);
            if (!stack.isEmpty()) {
                b.addBackpack(ItemKinds.item(stack, i));
            }
        }
        b.putExtra("backpack_size", ProtoValues.integer(CompanionEntity.BACKPACK_SIZE));
        b.putExtra("last_collected", ProtoValues.str(c.lastCollectedId()));
        b.putExtra("action", ProtoValues.str(c.level().isClientSide() ? "" : c.controller().currentAction()));
        return b.build();
    }

    // ------------------------------------------------------------------ control

    private static CommandResult control(MinecraftServer server, Command command) {
        ControlCompanionRequest req = command.getControlCompanion();
        CompanionEntity companion = findCompanion(server, req.getCompanionId());
        if (companion == null) {
            return Results.error(ResultCode.RESULT_CODE_NOT_FOUND, "companion not found: " + req.getCompanionId());
        }
        if (!(companion.level() instanceof ServerLevel level)) {
            return Results.error(ResultCode.RESULT_CODE_ERROR, "companion is not in a server level");
        }
        if (req.getActionCase() == ControlCompanionRequest.ActionCase.VOICE) {
            // Protocolo 1.10: só som; não é ordem (vale mesmo desligado) nem mexe na ação em andamento.
            return VoiceRelay.handle(server, companion, companion.getOwnerId(), req.getVoice());
        }
        CompanionController ctl = companion.controller();
        // Protocolo 1.6: desligado (vida chegou a 0) ele não executa ações; só a expressão e o nome mudam (compatibilidade
        // com o 1.6). Protocolo 1.9 (§22.5): desligado = o jogo segura o companheiro (cause "downed"); a resposta é
        // UNAVAILABLE com a mensagem da regra de controle e data.cause.
        if (companion.isPoweredOff() && req.getActionCase() != ControlCompanionRequest.ActionCase.EXPRESSION
                && req.getActionCase() != ControlCompanionRequest.ActionCase.RENAME) {
            return CompanionControl.unavailable(companion);
        }
        String action;
        String message = "accepted";
        CommandReply.Builder reply = CommandReply.newBuilder().setCode(ResultCode.RESULT_CODE_OK);
        switch (req.getActionCase()) {
            case MOVE_TO -> {
                CompanionMoveTo a = req.getMoveTo();
                if (!a.hasPosition()) {
                    return invalid("move_to.position is required");
                }
                action = "move_to";
                ctl.moveTo(EntityMapper.toVec3(a.getPosition()), speed(a.getSpeed()));
            }
            case FOLLOW -> {
                CompanionFollow a = req.getFollow();
                Entity target = a.getTargetId().isEmpty() ? companion.getOwner() : EntityMapper.find(server, a.getTargetId());
                if (target == null) {
                    return notFound(a.getTargetId().isEmpty() ? "owner is not online" : "target not found: " + a.getTargetId());
                }
                if (target == companion) {
                    return invalid("a companion cannot follow itself");
                }
                double min = a.getMinDistanceM() > 0.0 ? a.getMinDistanceM() : CompanionController.DEFAULT_FOLLOW_MIN;
                double max = a.getMaxDistanceM() > 0.0 ? a.getMaxDistanceM() : CompanionController.DEFAULT_FOLLOW_MAX;
                if (max < min) {
                    max = min + 4.0;
                }
                action = "follow";
                ctl.follow(target, min, max, speed(a.getSpeed()));
            }
            case ATTACK -> {
                CompanionAttack a = req.getAttack();
                if (a.getTargetId().isEmpty()) {
                    return invalid("attack.target_id is required");
                }
                Entity target = EntityMapper.find(server, a.getTargetId());
                if (target == null) {
                    return notFound("target not found: " + a.getTargetId());
                }
                if (!(target instanceof LivingEntity living) || target == companion) {
                    return invalid("target cannot be attacked: " + a.getTargetId());
                }
                action = "attack";
                ctl.attack(living);
            }
            case PICK_UP -> {
                CompanionPickUp a = req.getPickUp();
                action = "pick_up";
                if (!a.getEntityId().isEmpty()) {
                    Entity e = EntityMapper.find(server, a.getEntityId());
                    if (e == null) {
                        return notFound("item entity not found: " + a.getEntityId());
                    }
                    if (!(e instanceof ItemEntity item)) {
                        return invalid("entity is not a dropped item: " + a.getEntityId());
                    }
                    ctl.pickUp(item);
                } else {
                    // Sem entity_id: o mais próximo no raio, do tipo `item` ou, com item vazio, de qualquer tipo
                    // (como o SDK, o mock e os exemplos esperam).
                    Item item = null;
                    if (!a.getItem().isEmpty()) {
                        item = parseItem(a.getItem());
                        if (item == null) {
                            return invalid("unknown item: " + a.getItem());
                        }
                    }
                    double r = a.getRadiusM() > 0.0 ? Math.min(a.getRadiusM(), CompanionController.MAX_PICKUP_RADIUS)
                            : CompanionController.DEFAULT_PICKUP_RADIUS;
                    ctl.pickUpNearest(item, r);
                }
            }
            case GIVE -> {
                CompanionGive a = req.getGive();
                Entity target = a.getTargetId().isEmpty() ? companion.getOwner() : EntityMapper.find(server, a.getTargetId());
                if (target == null) {
                    return notFound(a.getTargetId().isEmpty() ? "owner is not online" : "target not found: " + a.getTargetId());
                }
                Item item;
                if (!a.getItem().isEmpty()) {
                    item = parseItem(a.getItem());
                    if (item == null) {
                        return invalid("unknown item: " + a.getItem());
                    }
                    if (!companion.hasItem(item)) {
                        return invalid("the companion does not carry " + a.getItem());
                    }
                } else {
                    // Protocolo 1.4: sem item = o último item coletado que ele ainda carrega (senão o da mão),
                    // para não entregar a espada depois de coletar uma maçã.
                    item = companion.defaultGiveItem();
                    if (item == null) {
                        return invalid("the companion is not carrying anything");
                    }
                }
                action = "give";
                reply.putData("item", ProtoValues.str(BuiltInRegistries.ITEM.getKey(item).toString()));
                ctl.give(target, item, Math.max(0, a.getCount()), a.getDrop());
            }
            case SAY -> {
                CompanionSay a = req.getSay();
                if (a.getText().isEmpty()) {
                    return invalid("say.text is required");
                }
                action = "say";
                int n = ctl.say(level, a.getText(), a.getRadiusM());
                reply.putData("recipients", ProtoValues.integer(n));
                message = "said";
            }
            case STOP -> {
                action = "stop";
                ctl.stop();
                message = "stopped";
            }
            case LOOK_AT -> {
                CompanionLookAt a = req.getLookAt();
                action = "look_at";
                switch (a.getTargetCase()) {
                    case POSITION -> ctl.lookAt(EntityMapper.toVec3(a.getPosition()));
                    case ENTITY_ID -> {
                        Entity target = EntityMapper.find(server, a.getEntityId());
                        if (target == null) {
                            return notFound("entity not found: " + a.getEntityId());
                        }
                        ctl.lookAt(target);
                    }
                    default -> {
                        return invalid("look_at needs position or entity_id");
                    }
                }
            }
            case PLAY_ANIMATION -> {
                CompanionPlayAnimation a = req.getPlayAnimation();
                String name = a.getAnimation();
                boolean none = name.isEmpty() || "none".equals(name) || "stop".equals(name);
                if (!none && CompanionAnimationSpecs.get(name) == null) {
                    return invalid("unknown animation '" + name + "'; known: " + String.join(", ", CompanionAnimationSpecs.names()));
                }
                action = "play_animation";
                ctl.playAnimation(none ? "" : name, a.getLoop(), a.getDurationMs());
            }
            case EQUIP -> {
                CompanionEquip a = req.getEquip();
                String slotName = a.getSlot().trim().toLowerCase(Locale.ROOT);
                boolean auto = slotName.isEmpty() || "auto".equals(slotName);
                EquipmentSlot slot = auto ? null : CompanionEntity.slotByName(slotName);
                if (!auto && slot == null) {
                    return invalid("unknown slot '" + a.getSlot() + "'; use auto, main, off, head, chest, legs or feet");
                }
                action = "equip";
                message = "equipped";
                List<String> changed = new ArrayList<>();
                if (a.getItem().isEmpty()) {
                    if (auto) {
                        changed.addAll(companion.autoEquip());
                        reply.putData("slot", ProtoValues.str("auto"))
                                .putData("item", ProtoValues.str(ItemKinds.id(companion.getMainHandItem())));
                    } else {
                        if (companion.equipBest(slot)) {
                            changed.add(CompanionEntity.slotName(slot) + "=" + ItemKinds.id(companion.getItemBySlot(slot)));
                        }
                        reply.putData("slot", ProtoValues.str(CompanionEntity.slotName(slot)))
                                .putData("item", ProtoValues.str(ItemKinds.id(companion.getItemBySlot(slot))));
                    }
                } else {
                    Item item = parseItem(a.getItem());
                    if (item == null) {
                        return invalid("unknown item: " + a.getItem());
                    }
                    CompanionEntity.EquipResult r = companion.equipItem(item, slot);
                    switch (r.status()) {
                        case NOT_CARRIED -> {
                            return notFound("the companion does not carry " + a.getItem());
                        }
                        case INCOMPATIBLE -> {
                            return invalid(a.getItem() + " cannot be equipped in slot "
                                    + CompanionEntity.slotName(r.slot()));
                        }
                        case NO_SPACE -> {
                            return Results.error(ResultCode.RESULT_CODE_UNAVAILABLE,
                                    "no room in the backpack for what is in slot " + CompanionEntity.slotName(r.slot()));
                        }
                        default -> {
                        }
                    }
                    String id = ItemKinds.id(companion.getItemBySlot(r.slot()));
                    changed.add(CompanionEntity.slotName(r.slot()) + "=" + id);
                    reply.putData("slot", ProtoValues.str(CompanionEntity.slotName(r.slot())))
                            .putData("item", ProtoValues.str(id));
                }
                reply.putData("changed", ProtoValues.strList(changed));
            }
            case RENAME -> {
                // Protocolo 1.5: troca o nome exibido em cima dele, na hora (não mexe na ação em andamento).
                // Vazio = sem nome visível. O EntityState (name, list_companions, snapshots) passa a mostrar o novo.
                CompanionRename a = req.getRename();
                String name = a.getName().strip();
                if (name.codePointCount(0, name.length()) > MAX_NAME_LENGTH) {
                    return invalid("rename.name is longer than " + MAX_NAME_LENGTH + " characters");
                }
                action = "rename";
                message = name.isEmpty() ? "name removed" : "renamed";
                companion.setCustomName(Component.literal(name));
                companion.setCustomNameVisible(!name.isEmpty());
                reply.putData("name", ProtoValues.str(name));
            }
            case EXPRESSION -> {
                // Protocolo 1.6: expressão na viseira, antena e cor do corpo (vale também desligado; não gera
                // action_finished). skin: "" = não muda, "default" = padrão, senão um nome da paleta.
                var a = req.getExpression();
                String face = a.getFace().trim().toLowerCase(Locale.ROOT);
                String antenna = a.getAntenna().trim().toLowerCase(Locale.ROOT);
                String skin = a.getSkin().trim().toLowerCase(Locale.ROOT);
                if (!face.isEmpty() && !CompanionFace.AUTO.equals(face) && !CompanionFace.FACES.contains(face)) {
                    return invalid("unknown face '" + a.getFace() + "'; known: auto, " + String.join(", ", CompanionFace.FACES));
                }
                if (!antenna.isEmpty() && CompanionFace.antennaMode(antenna) < 0) {
                    return invalid("unknown antenna '" + a.getAntenna() + "'; use on, off or blink");
                }
                if (!CompanionSkins.isValidRequest(skin)) {
                    return invalid("unknown skin '" + a.getSkin() + "'; known: " + CompanionSkins.DEFAULT + ", "
                            + String.join(", ", CompanionSkins.SKINS));
                }
                action = "expression";
                message = "expression set";
                companion.express(face, a.getDurationMs(), antenna);
                if (!skin.isEmpty()) {
                    companion.setSkin(skin);
                }
                String forced = companion.forcedFace();
                reply.putData("face", ProtoValues.str(forced.isEmpty() ? CompanionFace.AUTO : forced))
                        .putData("expression", ProtoValues.str(companion.getFaceName()))
                        .putData("antenna", ProtoValues.str(CompanionFace.antennaName(companion.getAntennaMode())))
                        .putData("skin", ProtoValues.str(companion.getSkin()))
                        .putData("powered", ProtoValues.bool(!companion.isPoweredOff()));
            }
            case WAIT -> {
                // Protocolo 1.9: espera (parado ou, com sandbox, passeando no raio) até outra ordem.
                CompanionWait a = req.getWait();
                if (!Double.isFinite(a.getRadiusM()) || a.getRadiusM() < 0.0) {
                    return invalid("wait.radius_m deve ser >= 0");
                }
                Vec3 at = null;
                if (a.hasPosition()) {
                    at = EntityMapper.toVec3(a.getPosition());
                    if (!Double.isFinite(at.x) || !Double.isFinite(at.y) || !Double.isFinite(at.z)) {
                        return invalid("wait.position com valores não finitos");
                    }
                }
                double radius = a.getRadiusM() > 0.0 ? Math.min(a.getRadiusM(), 32.0) : Capabilities.COMPANION_WAIT_RADIUS;
                action = "wait";
                message = a.getSandbox() ? "waiting (sandbox)" : "waiting";
                ctl.waitHere(at, a.getSandbox(), radius);
                reply.putData("mode", ProtoValues.str(a.getSandbox() ? "sandbox" : "stay"))
                        .putData("position", ProtoValues.vec3(at != null ? at : companion.position()));
                if (a.getSandbox()) {
                    reply.putData("radius_m", ProtoValues.num(radius));
                }
            }
            case APPEARANCE -> {
                // Protocolo 1.9: preset de cores do corpo (os nomes do CompanionExpression.skin; vazio = o padrão).
                CompanionAppearance a = req.getAppearance();
                String avatar = CompanionSkins.avatarOrNull(a.getAvatar());
                if (avatar == null) {
                    String msg = "unknown avatar '" + a.getAvatar() + "'; known: "
                            + String.join(", ", CompanionSkins.avatars());
                    return Results.ok(CommandReply.newBuilder()
                            .setCode(ResultCode.RESULT_CODE_INVALID_ARGUMENT)
                            .setMessage(msg)
                            .putData("reason", ProtoValues.str("unknown_avatar"))
                            .putData("avatars", ProtoValues.strList(CompanionSkins.avatars()))
                            .build());
                }
                action = "appearance";
                message = "appearance set";
                companion.setSkin(avatar);
                reply.putData("avatar", ProtoValues.str(avatar));
            }
            case USE_ABILITY -> {
                // Protocolo 1.9: o Minecraft não declara companion.abilities (defensivo: o bridge já recusa).
                return Results.unsupported("use_ability não existe no Minecraft (sem companion.abilities)");
            }
            case MINE, EXPLORE, OBTAIN, STAIRCASE -> {
                // Protocolo 1.8: macros aposentadas (decidir onde cavar/o que procurar é do host).
                return CompanionTaskCommands.retired(req.getActionCase());
            }
            case CRAFT, PLACE, BREAK_BLOCK, WALK, INTERACT -> {
                // Protocolo 1.6 (craft, place), 1.8 (break_block, walk) e 1.9 (interact): ações longas
                // (CompanionTaskCommands); fim por companion.action_finished.
                CommandResult bad = CompanionTaskCommands.control(level, companion, req, reply);
                if (bad != null) {
                    return bad;
                }
                action = CompanionTaskCommands.actionName(req.getActionCase());
                if (!reply.getMessage().isEmpty()) {
                    message = reply.getMessage(); // interact recusado na hora (accepted = false)
                }
            }
            default -> {
                return invalid("control_companion needs an action");
            }
        }
        reply.setMessage(message)
                .putData("action", ProtoValues.str(action))
                .setEntity(state(companion));
        return Results.ok(reply.build());
    }

    // ------------------------------------------------------------------ auxiliares

    /** EntityState do companheiro com os extras próprios (dono, ação, inventário, animação). */
    public static EntityState state(CompanionEntity c) {
        EntityState.Builder b = EntityMapper.state(c, false).toBuilder();
        b.setAnimation(c.currentAnimationLabel());
        if (c.getOwnerId() != null) {
            b.putExtra("owner", ProtoValues.str(c.getOwnerId().toString()));
        }
        if (!c.getVariant().isEmpty()) {
            b.putExtra("variant", ProtoValues.str(c.getVariant()));
        }
        b.putExtra("action", ProtoValues.str(c.level().isClientSide() ? "" : c.controller().currentAction()));
        b.putExtra("invulnerable", ProtoValues.bool(c.isInvulnerable()));
        // Protocolo 1.9 (§22.5): quem controla ("host" ou "game") e por quê ("downed" ou "").
        b.putExtra("control", ProtoValues.str(CompanionControl.control(c)));
        b.putExtra("control_cause", ProtoValues.str(CompanionControl.cause(c)));
        ValueList.Builder inv = ValueList.newBuilder();
        for (ItemStack stack : c.carriedItems()) {
            inv.addValues(ProtoValues.str(CompanionEvents.itemId(stack) + " x" + stack.getCount()));
        }
        b.putExtra("inventory", Value.newBuilder().setListValue(inv).build());
        return b.build();
    }

    static CompanionEntity findCompanion(MinecraftServer server, String id) {
        if (id == null || id.isEmpty()) {
            return null;
        }
        Entity e = EntityMapper.find(server, id);
        return e instanceof CompanionEntity c && c.isAlive() ? c : null;
    }

    private static Item parseItem(String id) {
        Identifier key = Identifier.tryParse(id);
        if (key == null || !BuiltInRegistries.ITEM.containsKey(key)) {
            return null;
        }
        return BuiltInRegistries.ITEM.getValue(key);
    }

    private static double speed(double requested) {
        if (requested <= 0.0) {
            return 1.0;
        }
        return Math.min(requested, 3.0);
    }

    private static CommandResult invalid(String message) {
        return Results.error(ResultCode.RESULT_CODE_INVALID_ARGUMENT, message);
    }

    private static CommandResult notFound(String message) {
        return Results.error(ResultCode.RESULT_CODE_NOT_FOUND, message);
    }
}
