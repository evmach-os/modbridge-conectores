package com.evmach.modbridge.features.client.autopilot;

import java.util.ArrayList;
import java.util.List;
import java.util.Locale;
import java.util.Map;

import com.evmach.modbridge.core.Values;
import com.evmach.modbridge.protocol.v1.Value;
import com.evmach.modbridge.server.ItemKinds;

import net.minecraft.client.multiplayer.MultiPlayerGameMode;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.world.InteractionHand;
import net.minecraft.world.InteractionResult;
import net.minecraft.world.entity.player.Inventory;
import net.minecraft.world.item.BlockItem;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.level.ClipContext;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.phys.AABB;
import net.minecraft.world.phys.BlockHitResult;
import net.minecraft.world.phys.HitResult;
import net.minecraft.world.phys.Vec3;

/**
 * {@code place}: põe o bloco na barra (da mochila, pelo clique de inventário), seleciona, agacha (para não abrir uma
 * mesa/baú em que for apoiar), mira suave na face do bloco de apoio e usa ({@code MultiPlayerGameMode#useItemOn}, o
 * clique direito). {@code position} = onde o bloco novo fica; {@code face} = a face clicada do bloco de apoio, que é a
 * direção do apoio para a posição ("up" = apoia no bloco de baixo — torre/chão; "north" = apoia no bloco ao sul — ponte,
 * tocha de parede); vazio = a melhor (chão, depois paredes, depois teto), à vista e ao alcance. Se a posição é a dos pés
 * do jogador (torre), ele pula e coloca embaixo no alto do pulo.
 *
 * <p>Ação curta: responde o comando no fim ({@code placed}, {@code block}, {@code position}, {@code face},
 * {@code slot}) ou com erro e {@code data.reason}: {@code no_item}, {@code not_a_block}, {@code occupied},
 * {@code occupied_by_player}, {@code no_support}, {@code out_of_reach}, {@code obstructed}, {@code cannot_select},
 * {@code rejected} (o jogo ou o servidor recusou), {@code timeout}, {@code interrupted}, {@code screen_open}.
 */
final class PlaceTask extends AutopilotTask {
    /** Espera (ticks) depois de colocar, para o servidor desfazer se recusou. */
    private static final int CONFIRM_TICKS = 3;
    /** Agachado por pelo menos isto (ticks) antes de usar, para o servidor saber. */
    private static final int SNEAK_TICKS = 2;
    /** Prazo do pulo da torre (ticks). */
    private static final int PILLAR_TICKS = 20;

    private enum Phase { AIM, JUMP, USE_WAIT, CONFIRM }

    private final BlockPos pos;
    private final String blockArg;
    private final String faceArg;
    private final long deadline;

    private Phase phase = Phase.AIM;
    private int phaseTicks;
    private int sneakTicks;
    private Item item;
    private String itemId = "";
    private int hotbarSlot = -1;
    private BlockPos support;
    private Direction face;
    private Vec3 hitPoint;
    private boolean pillar;
    private int countBefore;
    private BlockState originalState;

    PlaceTask(long requestId, BlockPos pos, String block, String face, long deadlineNanos) {
        super("place", requestId);
        this.pos = pos.immutable();
        this.blockArg = block == null ? "" : block.trim();
        this.faceArg = face == null ? "" : face.trim().toLowerCase(Locale.ROOT);
        this.deadline = deadlineNanos;
    }

    @Override
    boolean repliesAtEnd() {
        return true;
    }

    @Override
    long deadlineNanos() {
        return deadline;
    }

    /** Valida a face pedida antes de começar (INVALID_ARGUMENT na hora). null = ok. */
    static String validateFace(String raw) {
        String f = raw == null ? "" : raw.trim().toLowerCase(Locale.ROOT);
        if (f.isEmpty()) {
            return null;
        }
        return Direction.byName(f) == null ? "face inválida: '" + raw + "' (use up, down, north, south, east, west ou vazio)"
                : null;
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
        Inventory inventory = pilot.player.getInventory();
        // O item: o pedido, ou o bloco que já está na mão.
        if (blockArg.isEmpty()) {
            ItemStack held = inventory.getSelectedItem();
            if (!(held.getItem() instanceof BlockItem)) {
                return Outcome.fail("not_a_block");
            }
            item = held.getItem();
        } else {
            item = Hotbar.parseItem(blockArg);
            if (item == null) {
                return Outcome.fail("unknown_item").with("block", Values.of(blockArg));
            }
        }
        itemId = BuiltInRegistries.ITEM.getKey(item).toString();
        BlockState there = pilot.level.getBlockState(pos);
        originalState = there;
        if (!there.canBeReplaced()) {
            return Outcome.fail("occupied").with("there", Values.of(
                    BuiltInRegistries.BLOCK.getKey(there.getBlock()).toString()));
        }
        Item wanted = item;
        int invSlot = Hotbar.find(inventory, s -> s.is(wanted));
        if (invSlot < 0) {
            return Outcome.fail("no_item");
        }
        // Apoio e face.
        BlockPos feet = pilot.player.blockPosition();
        AABB cell = new AABB(pos);
        boolean insidePlayer = pilot.player.getBoundingBox().intersects(cell);
        if (insidePlayer) {
            Direction asked = faceArg.isEmpty() ? Direction.UP : Direction.byName(faceArg);
            if (!pos.equals(feet) || asked != Direction.UP) {
                return Outcome.fail("occupied_by_player");
            }
            pillar = true;
        }
        if (!chooseSupport(pilot)) {
            return lastFailure;
        }
        hotbarSlot = Hotbar.bringToHotbar(pilot, invSlot);
        if (hotbarSlot < 0) {
            return Outcome.fail("cannot_select");
        }
        pilot.select(hotbarSlot);
        countBefore = inventory.getItem(hotbarSlot).getCount();
        pilot.aim.lookAt(pilot.player, hitPoint);
        return null;
    }

    private Outcome lastFailure = Outcome.fail("no_support");

    /**
     * Acha o apoio: com {@code face}, o vizinho {@code pos - face}; sem, o primeiro que serve na ordem chão, paredes
     * (a mais de frente primeiro), teto. Serve = não substituível, face virada para os olhos, ponto ao alcance e à
     * vista. Guarda {@link #support}, {@link #face} e {@link #hitPoint}; senão {@link #lastFailure}.
     */
    private boolean chooseSupport(Pilot pilot) {
        List<Direction> faces = new ArrayList<>();
        if (!faceArg.isEmpty()) {
            faces.add(Direction.byName(faceArg));
        } else if (pillar) {
            faces.add(Direction.UP);
        } else {
            faces.add(Direction.UP);
            Vec3 eye = pilot.player.getEyePosition();
            Vec3 center = Vec3.atCenterOf(pos);
            List<Direction> sides = new ArrayList<>(List.of(Direction.NORTH, Direction.SOUTH, Direction.EAST,
                    Direction.WEST));
            // A face clicada fica do lado do apoio voltado para a posição; a mais virada para os olhos primeiro.
            sides.sort((a, b) -> Double.compare(facing(eye, center, b), facing(eye, center, a)));
            faces.addAll(sides);
            faces.add(Direction.DOWN);
        }
        String failure = "no_support";
        for (Direction d : faces) {
            BlockPos s = pos.relative(d.getOpposite());
            BlockState state = pilot.level.getBlockState(s);
            if (state.isAir() || state.canBeReplaced()) {
                continue;
            }
            Vec3 normal = d.getUnitVec3();
            Vec3 point = Vec3.atCenterOf(s).add(normal.scale(0.5));
            Vec3 eye = pilot.player.getEyePosition();
            if (!pillar) {
                if (eye.subtract(point).dot(normal) <= 0.0) {
                    failure = "obstructed"; // face de costas para os olhos
                    continue;
                }
                if (eye.distanceTo(point) > Pilot.REACH) {
                    failure = "too_far";
                    continue;
                }
                if (!visible(pilot, eye, point.subtract(normal.scale(0.05)), s)) {
                    failure = "obstructed";
                    continue;
                }
            } else if (eye.distanceTo(point) > Pilot.REACH + 1.5) {
                failure = "too_far";
                continue;
            }
            support = s;
            face = d;
            hitPoint = point;
            return true;
        }
        lastFailure = Outcome.fail(failure);
        return false;
    }

    /** Quanto o lado {@code d} da posição está virado para os olhos (para ordenar as paredes). */
    private static double facing(Vec3 eye, Vec3 center, Direction d) {
        Vec3 toEye = eye.subtract(center);
        double len = toEye.length();
        return len < 1.0E-6 ? 0.0 : toEye.dot(d.getUnitVec3()) / len;
    }

    private static boolean visible(Pilot pilot, Vec3 eye, Vec3 target, BlockPos expected) {
        BlockHitResult hit = pilot.level.clip(new ClipContext(eye, target, ClipContext.Block.COLLIDER,
                ClipContext.Fluid.NONE, pilot.player));
        return hit.getType() == HitResult.Type.MISS || hit.getBlockPos().equals(expected);
    }

    @Override
    Outcome tick(Pilot pilot) {
        phaseTicks++;
        MultiPlayerGameMode gameMode = pilot.minecraft.gameMode;
        if (gameMode == null) {
            return Outcome.fail("no_game_mode");
        }
        // Agachado o tempo todo: apoiar numa mesa/baú/porta coloca em vez de abrir.
        pilot.controls.halt();
        pilot.controls.sneak = true;
        sneakTicks = pilot.player.isShiftKeyDown() ? sneakTicks + 1 : 0;
        switch (phase) {
            case AIM -> {
                if (!pilot.level.getBlockState(pos).canBeReplaced()) {
                    return Outcome.fail("occupied");
                }
                if (!pillar && pilot.player.getBoundingBox().intersects(new AABB(pos))) {
                    return Outcome.fail("occupied_by_player");
                }
                if (pilot.aim.settled(pilot.player) && sneakTicks >= SNEAK_TICKS) {
                    phase = pillar ? Phase.JUMP : Phase.USE_WAIT;
                    phaseTicks = 0;
                    if (!pillar) {
                        return use(pilot, gameMode);
                    }
                }
                return null;
            }
            case JUMP -> {
                // Torre: pula e, com os pés acima da posição, coloca embaixo.
                if (pilot.player.onGround() && phaseTicks <= 2) {
                    pilot.controls.jump = true;
                }
                if (pilot.player.getY() >= pos.getY() + 1.0 && !pilot.player.getBoundingBox().intersects(new AABB(pos))) {
                    phase = Phase.USE_WAIT;
                    phaseTicks = 0;
                    return use(pilot, gameMode);
                }
                if (phaseTicks > PILLAR_TICKS) {
                    return Outcome.fail("rejected").with("detail", Values.of("o pulo não subiu o bastante"));
                }
                return null;
            }
            case USE_WAIT, CONFIRM -> {
                BlockState now = pilot.level.getBlockState(pos);
                if (now.equals(originalState)) {
                    return Outcome.fail("rejected"); // o servidor desfez (ou o jogo não colocou)
                }
                if (phaseTicks >= CONFIRM_TICKS) {
                    Autopilot.rememberPlaced(pos);
                    return Outcome.ok()
                            .with("placed", Values.of(true))
                            .with("placed_block", Values.of(BuiltInRegistries.BLOCK.getKey(now.getBlock()).toString()));
                }
                return null;
            }
            default -> {
                return null;
            }
        }
    }

    /** O clique direito na face do apoio, como o vanilla ({@code PlayerController#useItem}). */
    private Outcome use(Pilot pilot, MultiPlayerGameMode gameMode) {
        if (pilot.player.getInventory().getSelectedSlot() != hotbarSlot) {
            pilot.select(hotbarSlot);
        }
        ItemStack held = pilot.player.getItemInHand(InteractionHand.MAIN_HAND);
        if (!held.is(item)) {
            return Outcome.fail("no_item");
        }
        int oldCount = held.getCount();
        BlockHitResult hit = new BlockHitResult(hitPoint, face, support, false);
        InteractionResult result = gameMode.useItemOn(pilot.player, InteractionHand.MAIN_HAND, hit);
        if (result instanceof InteractionResult.Success success) {
            if (success.swingSource() == InteractionResult.SwingSource.PREDICTED) {
                pilot.player.swing(InteractionHand.MAIN_HAND, held.getInteractAnimation(), false);
                if (!held.isEmpty() && (held.getCount() != oldCount || pilot.player.hasInfiniteMaterials())) {
                    pilot.player.itemUsed(InteractionHand.MAIN_HAND);
                }
            }
            phase = Phase.CONFIRM;
            phaseTicks = 0;
            return null;
        }
        return Outcome.fail("rejected").with("result", Values.of(result.getClass().getSimpleName()));
    }

    @Override
    void describeEnd(Pilot pilot, Map<String, Value> data) {
        data.put("block", Values.of(itemId));
        data.put("position", Pilot.blockPos(pos));
        if (face != null) {
            data.put("face", Values.of(face.getSerializedName()));
        }
        if (support != null) {
            data.put("support", Pilot.blockPos(support));
        }
        data.put("slot", Values.of(hotbarSlot));
        if (pilot.player != null && hotbarSlot >= 0) {
            data.put("left", Values.of(ItemKinds.id(pilot.player.getInventory().getItem(hotbarSlot))
                    .equals(itemId) ? pilot.player.getInventory().getItem(hotbarSlot).getCount() : 0));
        }
        data.put("count_before", Values.of(countBefore));
    }
}
