package com.evmach.modbridge.client;

import java.util.Locale;
import java.util.UUID;

import com.evmach.modbridge.client.mixin.ClientInputAccessor;
import com.evmach.modbridge.client.mixin.MinecraftAccessor;
import com.evmach.modbridge.client.mixin.MultiPlayerGameModeAccessor;
import com.evmach.modbridge.core.ModBridgeCore;
import com.evmach.modbridge.core.Values;
import com.evmach.modbridge.link.GameLinkConnection;
import com.evmach.modbridge.protocol.v1.AttackRequest;
import com.evmach.modbridge.protocol.v1.ChatRequest;
import com.evmach.modbridge.protocol.v1.Command;
import com.evmach.modbridge.protocol.v1.CommandResult;
import com.evmach.modbridge.protocol.v1.EntityRef;
import com.evmach.modbridge.protocol.v1.InventoryState;
import com.evmach.modbridge.protocol.v1.LookRequest;
import com.evmach.modbridge.protocol.v1.SelectSlotRequest;
import com.evmach.modbridge.protocol.v1.SetMovementRequest;
import com.evmach.modbridge.protocol.v1.UseItemRequest;
import com.evmach.modbridge.server.ItemKinds;
import com.evmach.modbridge.server.Results;

import net.minecraft.client.Minecraft;
import net.minecraft.client.player.ClientInput;
import net.minecraft.client.player.LocalPlayer;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.network.protocol.game.ServerboundPlayerActionPacket;
import net.minecraft.network.protocol.game.ServerboundPunchPacket;
import net.minecraft.util.Mth;
import net.minecraft.world.InteractionHand;
import net.minecraft.world.InteractionResult;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.EquipmentSlot;
import net.minecraft.world.entity.player.Input;
import net.minecraft.world.entity.player.Inventory;
import net.minecraft.world.food.FoodConstants;
import net.minecraft.world.food.FoodData;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.phys.BlockHitResult;
import net.minecraft.world.phys.EntityHitResult;
import net.minecraft.world.phys.HitResult;
import net.minecraft.world.phys.Vec2;
import net.minecraft.world.phys.Vec3;

/**
 * Controle do protagonista no lado cliente: set_movement, look, jump, use_item, attack, chat e, no
 * protocolo 1.3, o inventário (get_inventory, select_slot, swap_hands). Tudo na thread do cliente (Minecraft#tick, LocalPlayer#aiStep e, para a mira suave do look,
 * MouseHandler#handleAccumulatedMovement a cada quadro; ver {@link AimAnimation}).
 */
public final class PlayerController {
    private static final float DEAD_ZONE = 0.05F;
    private static final int MAX_CHAT_LENGTH = 256;
    private static final int MAX_COMMAND_LENGTH = 32_000;
    /** Armadura vestida, na ordem de InventoryState.armor. */
    private static final EquipmentSlot[] ARMOR_SLOTS = {
            EquipmentSlot.HEAD, EquipmentSlot.CHEST, EquipmentSlot.LEGS, EquipmentSlot.FEET,
    };

    // set_movement
    private static boolean moveActive;
    private static float moveForward;
    private static float moveStrafe;
    private static boolean moveSprint;
    private static boolean moveSneak;
    private static long moveUntilNanos;
    // jump
    private static boolean pendingJump;
    // use_item com hold_ms
    private static boolean holdingUse;
    private static long useUntilNanos;

    private PlayerController() {
    }

    // ---------------------------------------------------------------- comandos

    /**
     * Aplica um comando do protagonista. Devolve null quando a resposta vai depois (look com giro
     * suave: {@link AimAnimation} responde pelo {@code link} quando a mira termina, com o
     * {@code request_id} de {@code received}).
     */
    public static CommandResult handle(Minecraft minecraft, GameLinkConnection link,
            GameLinkConnection.Received received) {
        Command command = received.command();
        LocalPlayer player = minecraft.player;
        if (player == null || minecraft.level == null) {
            return Results.unavailable("nenhum jogador local num mundo");
        }
        String playerId = playerIdOf(command);
        if (!playerId.isEmpty() && !playerId.equalsIgnoreCase(player.getStringUUID())
                && !playerId.equalsIgnoreCase(player.getName().getString())) {
            return Results.notFound("o lado cliente só controla o jogador local (" + player.getStringUUID() + ")");
        }
        switch (command.getOpCase()) {
            case SET_MOVEMENT:
                return setMovement(command.getSetMovement());
            case LOOK:
                return look(minecraft, player, command.getLook(), link, received);
            case JUMP:
                pendingJump = true;
                return Results.ok(Results.reply().putData("on_ground", Values.of(player.onGround())).build());
            case USE_ITEM:
                return useItem(minecraft, player, command.getUseItem());
            case ATTACK:
                return attack(minecraft, player, command.getAttack());
            case CHAT:
                return chat(player, command.getChat());
            case GET_INVENTORY:
                return getInventory(player, link);
            case SELECT_SLOT:
                return selectSlot(minecraft, player, command.getSelectSlot());
            case SWAP_HANDS:
                return swapHands(minecraft, player);
            default:
                return Results.unsupported("operação não suportada no lado cliente do Minecraft: " + command.getOpCase());
        }
    }

    /**
     * forward/strafe em [-1, 1] (strafe positivo = direita). duration_ms = 0 mantém até o próximo
     * comando; forward = strafe = 0 sem sprint/sneak devolve o controle ao teclado.
     */
    static CommandResult setMovement(SetMovementRequest req) {
        float forward = clamp(req.getForward(), -1.0F, 1.0F);
        float strafe = clamp(req.getStrafe(), -1.0F, 1.0F);
        if (Math.abs(forward) < DEAD_ZONE && Math.abs(strafe) < DEAD_ZONE && !req.getSprint() && !req.getSneak()) {
            moveActive = false;
            return Results.ok(Results.reply().putData("active", Values.of(false)).build());
        }
        moveForward = forward;
        moveStrafe = strafe;
        moveSprint = req.getSprint();
        moveSneak = req.getSneak();
        moveUntilNanos = req.getDurationMs() > 0L ? System.nanoTime() + req.getDurationMs() * 1_000_000L : 0L;
        moveActive = true;
        return Results.ok(Results.reply().putData("active", Values.of(true)).build());
    }

    /**
     * Gira a câmera até o alvo (rotation absoluta, delta relativo, position ou entity_id). Sem
     * {@code duration_ms}, o giro é automático pelo ângulo (100 a 250 ms); {@code duration_ms > 0}
     * fixa o tempo (até 5000 ms); {@code 0} (ou ângulo automático abaixo de 0,5°) é instantâneo e
     * responde na hora. Com giro, devolve null: {@link AimAnimation} responde quando a mira termina.
     * Um giro anterior ainda em andamento é respondido como substituído e o novo parte da rotação atual.
     */
    static CommandResult look(Minecraft minecraft, LocalPlayer player, LookRequest req, GameLinkConnection link,
            GameLinkConnection.Received received) {
        // Um giro anterior cujo tempo já acabou termina (e responde) normalmente antes deste.
        AimAnimation.advance(minecraft, 1.0F);
        float currentYaw = player.getYRot();
        float currentPitch = player.getXRot();
        float yaw;
        float pitch;
        Vec3 point = null;
        UUID entityId = null;
        switch (req.getTargetCase()) {
            case ROTATION:
                yaw = nearestYaw(currentYaw, req.getRotation().getYaw());
                pitch = req.getRotation().getPitch();
                break;
            case DELTA:
                yaw = currentYaw + req.getDelta().getYaw();
                pitch = currentPitch + req.getDelta().getPitch();
                break;
            case POSITION: {
                com.evmach.modbridge.protocol.v1.Vec3 p = req.getPosition();
                point = new Vec3(p.getX(), p.getY(), p.getZ());
                float[] rotation = rotationTo(player.getEyePosition(), point);
                yaw = nearestYaw(currentYaw, rotation[0]);
                pitch = rotation[1];
                break;
            }
            case ENTITY_ID: {
                Entity target = findEntity(minecraft, req.getEntityId());
                if (target == null) {
                    return Results.notFound("entidade não encontrada no cliente: " + req.getEntityId());
                }
                entityId = target.getUUID();
                point = target.getEyePosition();
                float[] rotation = rotationTo(player.getEyePosition(), point);
                yaw = nearestYaw(currentYaw, rotation[0]);
                pitch = rotation[1];
                break;
            }
            default:
                return Results.invalid("look exige rotation, delta, position ou entity_id");
        }
        if (!Float.isFinite(yaw) || !Float.isFinite(pitch)) {
            return Results.invalid("rotação inválida");
        }
        pitch = clamp(pitch, -90.0F, 90.0F);
        // Só um look válido substitui o giro em andamento (que para onde está e responde replaced).
        AimAnimation.supersede(player);
        long durationMs = AimMath.durationMs(req.hasDurationMs(), req.getDurationMs(), yaw - currentYaw,
                pitch - currentPitch);
        if (durationMs <= 0L) {
            applyRotation(player, yaw, pitch);
            return lookResult(yaw, pitch, 0L);
        }
        AimAnimation.start(link, received, player, durationMs, yaw, pitch, point, entityId);
        return null;
    }

    /** Põe a rotação de uma vez, sem interpolar entre ticks (yRotO/xRotO iguais ao valor novo). */
    static void applyRotation(LocalPlayer player, float yaw, float pitch) {
        player.setYRot(yaw);
        player.setXRot(pitch);
        player.setYHeadRot(yaw);
        player.yRotO = yaw;
        player.xRotO = pitch;
    }

    /** Resposta do look: yaw (em [-180, 180)), pitch e o tempo do giro em ms (0 = instantâneo). */
    static CommandResult lookResult(float yaw, float pitch, long durationMs) {
        return Results.ok(Results.reply()
                .putData("yaw", Values.of((double) Mth.wrapDegrees(yaw)))
                .putData("pitch", Values.of((double) pitch))
                .putData("duration_ms", Values.of(durationMs))
                .build());
    }

    static CommandResult useItem(Minecraft minecraft, LocalPlayer player, UseItemRequest req) {
        if (minecraft.gameMode == null) {
            return Results.unavailable("sem modo de jogo ativo");
        }
        String handName = req.getHand().trim().toLowerCase(Locale.ROOT);
        InteractionHand hand;
        if (handName.isEmpty() || handName.equals("main") || handName.equals("main_hand")) {
            hand = InteractionHand.MAIN_HAND;
        } else if (handName.equals("off") || handName.equals("off_hand") || handName.equals("offhand")) {
            hand = InteractionHand.OFF_HAND;
        } else {
            return Results.invalid("hand inválida: '" + req.getHand() + "' (use main ou off)");
        }
        if (minecraft.gameMode.isDestroying()) {
            return Results.failure("o jogador está quebrando um bloco");
        }
        if (player.isHandsBusy()) {
            return Results.failure("as mãos do jogador estão ocupadas");
        }
        ItemStack held = player.getItemInHand(hand);
        String outcome = "pass";
        HitResult hit = minecraft.hitResult;
        boolean done = false;
        if (hit != null && hit.getType() == HitResult.Type.ENTITY && hit instanceof EntityHitResult entityHit) {
            Entity target = entityHit.getEntity();
            if (player.isWithinEntityInteractionRange(target, 0.0)) {
                InteractionResult result = minecraft.gameMode.interact(player, target, entityHit, hand);
                if (result instanceof InteractionResult.Success success) {
                    if (success.swingSource() == InteractionResult.SwingSource.PREDICTED) {
                        player.swing(hand, held.getInteractAnimation(), false);
                    }
                    outcome = "interact_entity";
                    done = true;
                }
            }
        } else if (hit != null && hit.getType() == HitResult.Type.BLOCK && hit instanceof BlockHitResult blockHit) {
            int oldCount = held.getCount();
            InteractionResult result = minecraft.gameMode.useItemOn(player, hand, blockHit);
            if (result instanceof InteractionResult.Success success) {
                if (success.swingSource() == InteractionResult.SwingSource.PREDICTED) {
                    player.swing(hand, held.getInteractAnimation(), false);
                    if (!held.isEmpty() && (held.getCount() != oldCount || player.hasInfiniteMaterials())) {
                        player.itemUsed(hand);
                    }
                }
                outcome = "use_on_block";
                done = true;
            } else if (result instanceof InteractionResult.Fail) {
                outcome = "fail";
                done = true;
            }
        }
        if (!done && !held.isEmpty()) {
            InteractionResult result = minecraft.gameMode.useItem(player, hand);
            if (result instanceof InteractionResult.Success success) {
                if (success.swingSource() == InteractionResult.SwingSource.PREDICTED) {
                    player.swing(hand, held.getInteractAnimation(), false);
                }
                player.itemUsed(hand);
                outcome = "use_item";
            }
        }
        if (req.getHoldMs() > 0L) {
            holdingUse = true;
            useUntilNanos = System.nanoTime() + req.getHoldMs() * 1_000_000L;
            minecraft.options.keyUse.setDown(true);
        }
        return Results.ok(Results.reply()
                .putData("outcome", Values.of(outcome))
                .putData("hand", Values.of(hand == InteractionHand.MAIN_HAND ? "main" : "off"))
                .putData("using", Values.of(player.isUsingItem()))
                .build());
    }

    static CommandResult attack(Minecraft minecraft, LocalPlayer player, AttackRequest req) {
        if (minecraft.gameMode == null) {
            return Results.unavailable("sem modo de jogo ativo");
        }
        if (req.getTargetId().isEmpty()) {
            HitResult hit = minecraft.hitResult;
            String type = hit == null ? "none" : hit.getType().name().toLowerCase(Locale.ROOT);
            ((MinecraftAccessor) minecraft).modbridge$startAttack();
            return Results.ok(Results.reply().putData("hit_type", Values.of(type)).build());
        }
        Entity target = findEntity(minecraft, req.getTargetId());
        if (target == null) {
            return Results.notFound("entidade não encontrada no cliente: " + req.getTargetId());
        }
        if (target == player) {
            return Results.invalid("o jogador não pode atacar a si mesmo");
        }
        ItemStack held = player.getItemInHand(InteractionHand.MAIN_HAND);
        boolean inReach = player.isWithinEntityInteractionRange(target, 0.0);
        minecraft.gameMode.attack(player, target);
        player.swing(InteractionHand.MAIN_HAND, held.getAttackAnimation(), false);
        player.connection.send(ServerboundPunchPacket.INSTANCE);
        return Results.ok(Results.reply().putData("in_reach", Values.of(inReach)).build());
    }

    /** Texto começando com "/" vira comando do jogo; o resto vai para o chat. */
    static CommandResult chat(LocalPlayer player, ChatRequest req) {
        String text = sanitize(req.getMessage());
        if (text.isEmpty()) {
            return Results.invalid("mensagem vazia");
        }
        if (text.startsWith("/")) {
            String commandLine = text.substring(1);
            if (commandLine.length() > MAX_COMMAND_LENGTH) {
                commandLine = commandLine.substring(0, MAX_COMMAND_LENGTH);
            }
            if (commandLine.isBlank()) {
                return Results.invalid("comando vazio");
            }
            player.connection.sendCommand(commandLine);
            return Results.ok(Results.reply().putData("command", Values.of(true)).build());
        }
        if (text.length() > MAX_CHAT_LENGTH) {
            text = text.substring(0, MAX_CHAT_LENGTH);
        }
        player.connection.sendChat(text);
        return Results.ok(Results.reply().putData("command", Values.of(false)).build());
    }

    // ---------------------------------------------------------------- inventário (protocolo 1.3)

    /**
     * Inventário do jogador local como o cliente o vê: a barra inteira (0-8, vazio = id ""), mão
     * principal (o slot selecionado), mão secundária e armadura vestida (slot -1; a armadura leva
     * {@code extra.equipment_slot}), mochila (9-35, só os ocupados) e fome/saturação ({@code FoodData}, 0..20).
     */
    static CommandResult getInventory(LocalPlayer player, GameLinkConnection link) {
        Inventory inventory = player.getInventory();
        int selected = inventory.getSelectedSlot();
        int hotbarSize = Inventory.getSelectionSize();
        InventoryState.Builder state = InventoryState.newBuilder()
                .setPlayer(EntityRef.newBuilder()
                        .setGame(ModBridgeCore.GAME)
                        .setSession(link == null ? "" : link.sessionId())
                        .setId(player.getStringUUID()))
                .setSelectedSlot(selected);
        for (int slot = 0; slot < hotbarSize; slot++) {
            state.addHotbar(ItemKinds.item(inventory.getItem(slot), slot));
        }
        state.setMainHand(ItemKinds.item(inventory.getSelectedItem(), selected));
        state.setOffHand(ItemKinds.item(player.getOffhandItem(), -1));
        for (EquipmentSlot slot : ARMOR_SLOTS) {
            ItemStack worn = player.getItemBySlot(slot);
            if (!worn.isEmpty()) {
                state.addArmor(ItemKinds.item(worn, -1).toBuilder()
                        .putExtra("equipment_slot", Values.of(slot.getSerializedName()))
                        .build());
            }
        }
        for (int slot = hotbarSize; slot < Inventory.INVENTORY_SIZE; slot++) {
            ItemStack stack = inventory.getItem(slot);
            if (!stack.isEmpty()) {
                state.addBackpack(ItemKinds.item(stack, slot));
            }
        }
        FoodData food = player.getFoodData();
        state.setFood(food.getFoodLevel())
                .setMaxFood(FoodConstants.MAX_FOOD)
                .setSaturation(food.getSaturationLevel())
                .putExtra("creative", Values.of(player.isCreative()))
                .putExtra("spectator", Values.of(player.isSpectator()))
                .putExtra("using_item", Values.of(player.isUsingItem()));
        return Results.okInventory(state.build());
    }

    /**
     * Seleciona um slot da barra (0-8 = teclas 1 a 9), como as teclas numéricas do vanilla
     * ({@code Inventory#setSelectedSlot}); o servidor é avisado na hora (ServerboundSetCarriedItemPacket).
     * No espectador as teclas 1-9 são do menu de espectador: FAILURE.
     */
    static CommandResult selectSlot(Minecraft minecraft, LocalPlayer player, SelectSlotRequest req) {
        int size = Inventory.getSelectionSize();
        int slot = req.getSlot();
        if (slot < 0 || slot >= size) {
            return Results.invalid("slot fora da barra de atalhos: " + slot + " (use 0 a " + (size - 1) + ")");
        }
        if (player.isSpectator()) {
            return Results.failure("o jogador está no modo espectador (sem barra de atalhos)");
        }
        Inventory inventory = player.getInventory();
        int previous = inventory.getSelectedSlot();
        inventory.setSelectedSlot(slot);
        sendCarriedItem(minecraft);
        return Results.ok(Results.reply()
                .putData("slot", Values.of(slot))
                .putData("item", Values.of(ItemKinds.id(inventory.getSelectedItem())))
                .putData("previous_slot", Values.of(previous))
                .build());
    }

    /**
     * Troca os itens das mãos como a tecla F ({@code Minecraft#handleKeybinds}): manda
     * ServerboundPlayerActionPacket(SWAP_ITEM_WITH_OFFHAND) e o servidor troca. O cliente não prevê a
     * troca (como no vanilla): o inventário local muda quando o servidor confirmar, em 1 ou 2 ticks.
     * Responde com os ids previstos depois da troca e o slot da barra envolvido.
     */
    static CommandResult swapHands(Minecraft minecraft, LocalPlayer player) {
        if (player.isSpectator()) {
            return Results.failure("o jogador está no modo espectador e não troca os itens das mãos");
        }
        // O servidor troca com o slot que ele acha selecionado: um select_slot no mesmo tick vai antes.
        sendCarriedItem(minecraft);
        Inventory inventory = player.getInventory();
        ItemStack main = inventory.getSelectedItem();
        ItemStack off = player.getOffhandItem();
        String predictedMain = ItemKinds.id(off);
        String predictedOff = ItemKinds.id(main);
        player.connection.send(new ServerboundPlayerActionPacket(
                ServerboundPlayerActionPacket.Action.SWAP_ITEM_WITH_OFFHAND, BlockPos.ZERO, Direction.DOWN));
        return Results.ok(Results.reply()
                .putData("main_hand", Values.of(predictedMain))
                .putData("off_hand", Values.of(predictedOff))
                .putData("slot", Values.of(inventory.getSelectedSlot()))
                .build());
    }

    /** MultiPlayerGameMode#ensureHasSentCarriedItem: manda o slot selecionado se ele mudou. */
    private static void sendCarriedItem(Minecraft minecraft) {
        if (minecraft.gameMode != null) {
            ((MultiPlayerGameModeAccessor) minecraft.gameMode).modbridge$ensureHasSentCarriedItem();
        }
    }

    // ---------------------------------------------------------------- ticks

    /**
     * Minecraft#tick: expira movimento e uso segurado e avança a mira suave (se a janela não estiver
     * desenhando quadros, é o tick que leva o giro até o fim).
     */
    public static void onClientTick(Minecraft minecraft) {
        long now = System.nanoTime();
        if (moveActive && moveUntilNanos != 0L && now - moveUntilNanos >= 0L) {
            moveActive = false;
        }
        if (holdingUse) {
            if (minecraft.player == null || now - useUntilNanos >= 0L) {
                minecraft.options.keyUse.setDown(false);
                holdingUse = false;
            } else {
                minecraft.options.keyUse.setDown(true);
            }
        }
        AimAnimation.advance(minecraft, 1.0F);
    }

    /**
     * Todo quadro, no fim de MouseHandler#handleAccumulatedMovement (depois de o mouse girar o
     * jogador e antes de desenhar): avança a mira suave do look.
     */
    public static void onFrame(Minecraft minecraft) {
        if (!AimAnimation.isActive()) {
            return;
        }
        AimAnimation.advance(minecraft, minecraft.getDeltaTracker().getGameTimeDeltaPartialTick(true));
    }

    /** Logo depois de ClientInput#tick no LocalPlayer#aiStep: troca o input do teclado pelo do ModBridge. */
    public static void onInputTick(LocalPlayer player) {
        ClientInput input = player.input;
        if (input == null) {
            return;
        }
        if (moveActive) {
            Input user = input.keyPresses;
            boolean forward = moveForward > DEAD_ZONE;
            boolean backward = moveForward < -DEAD_ZONE;
            boolean right = moveStrafe > DEAD_ZONE;
            boolean left = moveStrafe < -DEAD_ZONE;
            input.keyPresses = new Input(forward, backward, left, right, user.jump() || pendingJump, moveSneak,
                    moveSprint);
            Vec2 move = new Vec2(-moveStrafe, moveForward);
            if (move.lengthSquared() > 1.0F) {
                move = move.normalized();
            }
            ((ClientInputAccessor) input).modbridge$setMoveVector(move);
            pendingJump = false;
        } else if (pendingJump) {
            input.makeJump();
            pendingJump = false;
        }
    }

    /** Cancela a mira suave em andamento, respondendo UNAVAILABLE (link parando, saída do mundo). */
    public static void abortLook(String reason) {
        AimAnimation.abort(reason);
    }

    /**
     * Protocolo 1.7 ({@code stop} do piloto automático): solta o movimento do {@code set_movement}, o pulo pendente e
     * o botão de usar segurado ({@code hold_ms}); um giro do {@code look} em andamento para onde está (respondido como
     * substituído).
     */
    public static void releaseInputs(Minecraft minecraft) {
        moveActive = false;
        pendingJump = false;
        if (holdingUse) {
            holdingUse = false;
            minecraft.options.keyUse.setDown(false);
        }
        if (minecraft.player != null) {
            AimAnimation.supersede(minecraft.player);
        }
    }

    /** Solta tudo (ao sair do mundo). */
    public static void reset(Minecraft minecraft) {
        AimAnimation.abort("o jogador saiu do mundo durante o giro do look");
        moveActive = false;
        pendingJump = false;
        if (holdingUse) {
            holdingUse = false;
            minecraft.options.keyUse.setDown(false);
        }
    }

    // ---------------------------------------------------------------- utilitários

    private static String playerIdOf(Command command) {
        switch (command.getOpCase()) {
            case SET_MOVEMENT:
                return command.getSetMovement().getPlayerId();
            case LOOK:
                return command.getLook().getPlayerId();
            case JUMP:
                return command.getJump().getPlayerId();
            case USE_ITEM:
                return command.getUseItem().getPlayerId();
            case ATTACK:
                return command.getAttack().getPlayerId();
            case CHAT:
                return command.getChat().getPlayerId();
            case GET_INVENTORY:
                return command.getGetInventory().getPlayerId();
            case SELECT_SLOT:
                return command.getSelectSlot().getPlayerId();
            case SWAP_HANDS:
                return command.getSwapHands().getPlayerId();
            default:
                return "";
        }
    }

    private static Entity findEntity(Minecraft minecraft, String id) {
        if (minecraft.level == null || id == null || id.isEmpty()) {
            return null;
        }
        UUID uuid;
        try {
            uuid = UUID.fromString(id.trim());
        } catch (IllegalArgumentException e) {
            return null;
        }
        return minecraft.level.getEntity(uuid);
    }

    /** {yaw, pitch} (convenção do Minecraft) para olhar de {@code from} para {@code to}. */
    static float[] rotationTo(Vec3 from, Vec3 to) {
        double dx = to.x - from.x;
        double dy = to.y - from.y;
        double dz = to.z - from.z;
        double horizontal = Math.sqrt(dx * dx + dz * dz);
        float yaw = (float) (Mth.atan2(dz, dx) * (180.0 / Math.PI)) - 90.0F;
        float pitch = (float) (-(Mth.atan2(dy, horizontal) * (180.0 / Math.PI)));
        return new float[] {yaw, pitch};
    }

    /** O yaw equivalente a {@code target} mais próximo de {@code current} (evita giros de 360°). */
    static float nearestYaw(float current, float target) {
        return current + Mth.wrapDegrees(target - current);
    }

    static float clamp(float v, float min, float max) {
        return v < min ? min : (v > max ? max : v);
    }

    /** Remove caracteres que o servidor rejeita no chat (controle e '§'). */
    private static String sanitize(String raw) {
        if (raw == null) {
            return "";
        }
        StringBuilder sb = new StringBuilder(raw.length());
        for (int i = 0; i < raw.length(); i++) {
            char c = raw.charAt(i);
            if (c == '\u00a7' || c < ' ' || c == 127) {
                continue;
            }
            sb.append(c);
        }
        return sb.toString().trim();
    }
}
