package com.evmach.modbridge.features.client.autopilot;

import java.util.Map;

import com.evmach.modbridge.core.Values;
import com.evmach.modbridge.protocol.v1.Value;
import com.evmach.modbridge.server.ItemKinds;

import net.minecraft.client.multiplayer.MultiPlayerGameMode;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.network.protocol.game.ServerboundPunchPacket;
import net.minecraft.world.InteractionHand;
import net.minecraft.world.entity.player.Inventory;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.level.ClipContext;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.phys.AABB;
import net.minecraft.world.phys.BlockHitResult;
import net.minecraft.world.phys.HitResult;
import net.minecraft.world.phys.Vec3;
import net.minecraft.world.phys.shapes.VoxelShape;

/**
 * {@code mine_block}: escolhe a ferramenta ({@link ToolChoice}), mira suave numa face visível do bloco e segura o
 * ataque até quebrar, pela mesma via do clique esquerdo segurado ({@code MultiPlayerGameMode#continueDestroyBlock}
 * + balanço do braço, como {@code Minecraft#continueAttack}); enquanto isso o {@code continueAttack} do vanilla fica
 * de fora (mixin), para a janela sem foco não cancelar a quebra. Confere que quebrou (o servidor pode desfazer: tenta
 * de novo uma vez, depois {@code rejected}). Com {@code collect}, anda por cima dos drops perto (3,5 m).
 *
 * <p>Recusas: {@code no_block}, {@code not_mineable} (líquido), {@code unbreakable}, {@code protected} (bloco de
 * construção óbvio, {@link BuildingBlocks}), {@code restricted} (modo aventura/proteção), {@code out_of_reach} (mais
 * de 4,5 m, também no meio), {@code obstructed} (nenhuma face à vista; {@code blocked_by}), {@code missing_tool}
 * (exige ferramenta que ele não tem; {@code needed}), {@code no_free_hand} (a barra só tem armas).
 */
final class MineBlockTask extends AutopilotTask {
    /** Espera (ticks) depois de o bloco sumir no cliente, para o servidor desfazer se recusou. */
    private static final int CONFIRM_TICKS = 5;
    /** Tempo máximo para a mira assentar (ticks). */
    private static final int AIM_TICKS = 40;
    /** Recolher os drops: raio (m) em volta do bloco e tempo máximo (ticks). */
    private static final double COLLECT_RADIUS = 3.5;
    private static final int COLLECT_TICKS = 20 * 8;
    /** Folga do alcance durante a quebra (m), para um empurrão pequeno não cancelar. */
    private static final double REACH_SLACK = 0.25;
    /** Quebra mais longa aceita (ticks; 60 s). */
    private static final int MAX_BREAK_TICKS = 20 * 60;

    private enum Phase { AIM, BREAK, CONFIRM, COLLECT }

    private final BlockPos pos;
    private final boolean collect;

    private Phase phase = Phase.AIM;
    private int phaseTicks;
    private int retries;
    private Block originalBlock;
    private String blockId = "";
    private Direction face = Direction.UP;
    private int hotbarSlot = -1;
    private String toolId = "";
    private boolean toolOfKind;
    private int expectedTicks = 1;
    private int maxBreakTicks;
    private boolean destroying;
    private Map<String, Integer> before;
    private DropCollector collector;

    MineBlockTask(long requestId, BlockPos pos, boolean collect) {
        super("mine_block", requestId);
        this.pos = pos.immutable();
        this.collect = collect;
    }

    @Override
    Outcome begin(Pilot pilot) {
        MultiPlayerGameMode gameMode = pilot.minecraft.gameMode;
        if (gameMode == null) {
            return Outcome.fail("no_game_mode");
        }
        if (!pilot.level.isLoaded(pos)) {
            return Outcome.fail("not_loaded");
        }
        BlockState state = pilot.level.getBlockState(pos);
        originalBlock = state.getBlock();
        blockId = BuiltInRegistries.BLOCK.getKey(originalBlock).toString();
        if (state.isAir()) {
            return Outcome.fail("no_block");
        }
        if (state.liquid()) {
            return Outcome.fail("not_mineable");
        }
        if (BuildingBlocks.isObvious(state) && !Autopilot.placedByPilot(pos)) {
            return Outcome.fail("protected");
        }
        if (state.getDestroySpeed(pilot.level, pos) < 0.0F) {
            return Outcome.fail("unbreakable");
        }
        if (pilot.player.blockActionRestricted(pilot.level, pos, gameMode.getPlayerMode())) {
            return Outcome.fail("restricted");
        }
        double distance = pilot.reachTo(pos);
        if (distance > Pilot.REACH) {
            return Outcome.fail("too_far").with("distance", Values.of(distance));
        }
        Vec3 aimPoint = chooseFace(pilot, state);
        if (aimPoint == null) {
            Outcome blocked = Outcome.fail("obstructed");
            describeObstruction(pilot, blocked);
            return blocked;
        }
        Inventory inventory = pilot.player.getInventory();
        ToolChoice.Choice choice = ToolChoice.choose(inventory, state);
        if (choice.missing()) {
            return Outcome.fail("missing_tool").with("needed", Values.of(choice.needed()));
        }
        if (choice.slot() < 0) {
            return Outcome.fail("no_free_hand");
        }
        hotbarSlot = Hotbar.bringToHotbar(pilot, choice.slot());
        if (hotbarSlot < 0) {
            return Outcome.fail("cannot_select");
        }
        pilot.select(hotbarSlot);
        ItemStack tool = inventory.getItem(hotbarSlot);
        toolId = ItemKinds.id(tool);
        toolOfKind = choice.tool();
        float perTick = state.getDestroyProgress(pilot.player, pilot.level, pos);
        if (!(perTick > 0.0F)) {
            return Outcome.fail("unbreakable");
        }
        expectedTicks = Math.max(1, (int) Math.ceil(1.0 / Math.min(1.0F, perTick)));
        maxBreakTicks = Math.min(MAX_BREAK_TICKS, expectedTicks * 2 + 40);
        before = pilot.countItems();
        pilot.aim.lookAt(pilot.player, aimPoint);
        return null;
    }

    @Override
    void describeStart(Map<String, Value> data) {
        data.put("block", Values.of(blockId));
        data.put("position", Pilot.blockPos(pos));
        data.put("tool", Values.of(toolId));
        data.put("slot", Values.of(hotbarSlot));
        data.put("expected_ticks", Values.of(expectedTicks));
    }

    @Override
    Outcome tick(Pilot pilot) {
        phaseTicks++;
        MultiPlayerGameMode gameMode = pilot.minecraft.gameMode;
        if (gameMode == null) {
            return Outcome.fail("no_game_mode");
        }
        if ((phase == Phase.AIM || phase == Phase.BREAK) && pilot.reachTo(pos) > Pilot.REACH + REACH_SLACK) {
            return Outcome.fail("too_far").with("distance", Values.of(pilot.reachTo(pos)));
        }
        BlockState now = pilot.level.getBlockState(pos);
        switch (phase) {
            case AIM -> {
                if (!now.is(originalBlock)) {
                    return Outcome.fail("no_block"); // sumiu antes de ele bater
                }
                pilot.progress(this, "mirando", blockId, 0.0, 0L, null);
                if (pilot.aim.settled(pilot.player) || phaseTicks > AIM_TICKS) {
                    phase = Phase.BREAK;
                    phaseTicks = 0;
                }
                return null;
            }
            case BREAK -> {
                if (!now.is(originalBlock)) {
                    phase = Phase.CONFIRM;
                    phaseTicks = 0;
                    return null;
                }
                if (phaseTicks > maxBreakTicks) {
                    return Outcome.fail("timeout");
                }
                pilot.progress(this, "quebrando", blockId,
                        Math.min(0.9, (double) phaseTicks / expectedTicks), 1000L, null);
                if (pilot.player.getInventory().getSelectedSlot() != hotbarSlot) {
                    pilot.select(hotbarSlot); // alguém trocou o slot no meio: volta para a ferramenta
                }
                destroying = true;
                if (gameMode.continueDestroyBlock(pos, face)) {
                    ItemStack held = pilot.player.getItemInHand(InteractionHand.MAIN_HAND);
                    pilot.player.swing(InteractionHand.MAIN_HAND, held.getAttackAnimation(), false);
                    pilot.player.connection.send(ServerboundPunchPacket.INSTANCE);
                }
                return null;
            }
            case CONFIRM -> {
                if (now.is(originalBlock)) {
                    // O servidor desfez a quebra (proteção do spawn, outro plugin...): tenta mais uma vez.
                    if (retries++ < 1) {
                        phase = Phase.BREAK;
                        phaseTicks = 0;
                        return null;
                    }
                    return Outcome.fail("rejected");
                }
                if (phaseTicks < CONFIRM_TICKS) {
                    return null;
                }
                destroying = false;
                if (!collect) {
                    return Outcome.ok();
                }
                collector = new DropCollector(Vec3.atCenterOf(pos), COLLECT_RADIUS);
                pilot.aim.clear();
                phase = Phase.COLLECT;
                phaseTicks = 0;
                return null;
            }
            case COLLECT -> {
                pilot.progress(this, "recolhendo", "drops de " + blockId, 0.9, 0L, null);
                if (collector.tick(pilot) || phaseTicks > COLLECT_TICKS) {
                    pilot.controls.halt();
                    return Outcome.ok();
                }
                return null;
            }
            default -> {
                return null;
            }
        }
    }

    @Override
    boolean ownsAttack() {
        return phase != Phase.COLLECT;
    }

    @Override
    void release(Pilot pilot) {
        if (destroying && pilot.minecraft != null && pilot.minecraft.gameMode != null
                && pilot.minecraft.gameMode.isDestroying()) {
            pilot.minecraft.gameMode.stopDestroyBlock();
        }
        destroying = false;
    }

    @Override
    void describeEnd(Pilot pilot, Map<String, Value> data) {
        data.put("block", Values.of(blockId));
        data.put("position", Pilot.blockPos(pos));
        data.put("tool", Values.of(toolId));
        data.put("tool_of_kind", Values.of(toolOfKind));
        data.put("face", Values.of(face.getSerializedName()));
        if (pilot.player != null && before != null) {
            // items = o que entrou no inventário ("id xN"); collected = algo entrou (como o mock); drop = o primeiro.
            java.util.List<String> items = pilot.gainedSince(before);
            data.put("items", Values.ofStrings(items));
            data.put("collected", Values.of(!items.isEmpty()));
            if (!items.isEmpty()) {
                data.put("drop", Values.of(items.get(0)));
            }
        }
    }

    // ---------------------------------------------------------------- mira

    /**
     * O ponto para mirar: o centro da face exposta (vizinho que não é bloco cheio), virada para os olhos e à vista
     * (raio de colisão até um pouco dentro do bloco), a mais de frente. Guarda a face em {@link #face}. null = nenhuma
     * à vista.
     */
    private Vec3 chooseFace(Pilot pilot, BlockState state) {
        Vec3 eye = pilot.player.getEyePosition();
        VoxelShape shape = state.getShape(pilot.level, pos);
        AABB box = shape.isEmpty() ? new AABB(0.0, 0.0, 0.0, 1.0, 1.0, 1.0) : shape.bounds();
        double cx = pos.getX() + (box.minX + box.maxX) / 2.0;
        double cy = pos.getY() + (box.minY + box.maxY) / 2.0;
        double cz = pos.getZ() + (box.minZ + box.maxZ) / 2.0;
        Vec3 best = null;
        double bestCos = -2.0;
        for (Direction d : Direction.values()) {
            BlockPos neighbor = pos.relative(d);
            if (pilot.level.getBlockState(neighbor).isCollisionShapeFullBlock(pilot.level, neighbor)) {
                continue; // face escondida
            }
            Vec3 normal = d.getUnitVec3();
            double fx = d.getStepX() > 0 ? pos.getX() + box.maxX : d.getStepX() < 0 ? pos.getX() + box.minX : cx;
            double fy = d.getStepY() > 0 ? pos.getY() + box.maxY : d.getStepY() < 0 ? pos.getY() + box.minY : cy;
            double fz = d.getStepZ() > 0 ? pos.getZ() + box.maxZ : d.getStepZ() < 0 ? pos.getZ() + box.minZ : cz;
            Vec3 facePoint = new Vec3(fx, fy, fz);
            Vec3 toEye = eye.subtract(facePoint);
            double len = toEye.length();
            if (len < 1.0E-6) {
                continue;
            }
            double cos = toEye.dot(normal) / len;
            if (cos <= 0.0) {
                continue; // de costas para os olhos
            }
            if (cos > bestCos && visible(pilot, eye, facePoint.subtract(normal.scale(0.05)))) {
                best = facePoint;
                bestCos = cos;
                face = d;
            }
        }
        if (best == null) {
            Vec3 center = new Vec3(cx, cy, cz);
            if (visible(pilot, eye, center)) {
                Vec3 v = eye.subtract(center);
                face = Direction.getApproximateNearest(v.x, v.y, v.z);
                best = center;
            }
        }
        return best;
    }

    /** O raio de colisão dos olhos até {@code target} não bate em outro bloco antes. */
    private boolean visible(Pilot pilot, Vec3 eye, Vec3 target) {
        BlockHitResult hit = pilot.level.clip(new ClipContext(eye, target, ClipContext.Block.COLLIDER,
                ClipContext.Fluid.NONE, pilot.player));
        return hit.getType() == HitResult.Type.MISS || hit.getBlockPos().equals(pos);
    }

    /** {@code blocked_by}/{@code blocked_at}: o primeiro bloco no caminho dos olhos até o centro. */
    private void describeObstruction(Pilot pilot, Outcome outcome) {
        Vec3 eye = pilot.player.getEyePosition();
        BlockHitResult hit = pilot.level.clip(new ClipContext(eye, Vec3.atCenterOf(pos), ClipContext.Block.COLLIDER,
                ClipContext.Fluid.NONE, pilot.player));
        if (hit.getType() == HitResult.Type.BLOCK && !hit.getBlockPos().equals(pos)) {
            BlockPos at = hit.getBlockPos();
            outcome.with("blocked_by", Values.of(
                    BuiltInRegistries.BLOCK.getKey(pilot.level.getBlockState(at).getBlock()).toString()));
            outcome.with("blocked_at", Pilot.blockPos(at));
        }
    }
}
