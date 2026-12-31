package com.evmach.modbridge.features.companion;

import com.evmach.modbridge.features.util.ProtoValues;
import com.evmach.modbridge.protocol.v1.Value;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.tags.FluidTags;
import net.minecraft.world.item.BlockItem;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.StandingAndWallBlockItem;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.phys.Vec3;

/**
 * Ação {@code place} (protocolo 1.6): coloca um bloco que ele carrega. Sem posição: à frente dele, no chão
 * (ou dos lados/atrás, se a frente estiver ocupada). Com posição: anda até alcançá-la (4,5 m) e coloca, com a
 * orientação do jogo (troncos, tochas na parede...). Protocolo 1.8, {@code face}: encosta na face pedida do bloco de
 * apoio ({@code posição - face}; sem apoio ali → {@code no_support}); sem face, a melhor (chão, paredes viradas para
 * ele, teto) — sem apoio nenhum, coloca como antes (no ar, como um dispensador). {@code pick_up_after}: o bloco fica marcado como
 * temporário e ele o recolhe depois — o próximo {@code craft} que usar a mesa recolhe no fim; senão, quando ele
 * se afasta ou depois de um minuto parado perto. Na célula onde ele está de pé: pula e põe o bloco embaixo, como um
 * jogador subindo em torre (sem espaço para a cabeça → {@code no_space}).
 */
final class CompanionPlaceTask extends CompanionTask {
    private static final double REACH = 4.5;
    private static final int PLACE_DELAY = 5;

    private final Item item;
    private final Vec3 position;
    private final boolean pickUpAfter;
    /** Face do apoio pedida (protocolo 1.8); null = a melhor. */
    private final Direction face;
    private BlockPos target;
    private CompanionWalker walker;
    private long placeAt = -1L;
    private boolean placed;
    /** Quantas vezes pulou para pôr o bloco embaixo dele. */
    private int jumps;
    private long jumpedAt;
    private int centering;
    private static final int MAX_JUMPS = 4;

    CompanionPlaceTask(CompanionEntity mob, CompanionController controller, Item item, Vec3 position, boolean pickUpAfter,
                       Direction face) {
        super(mob, controller, "place");
        this.item = item;
        this.position = position;
        this.pickUpAfter = pickUpAfter;
        this.face = face;
    }

    @Override
    int timeoutTicks() {
        return 20 * 45;
    }


    @Override
    protected Result work(ServerLevel level, long now) {
        if (this.target == null) {
            if (this.position == null) {
                this.target = CompanionWork.placeSpotNear(level, this.mob);
                if (this.target == null) {
                    return Result.fail("no_space");
                }
            } else {
                this.target = BlockPos.containing(this.position);
                if (!level.isLoaded(this.target) || level.isOutsideBuildHeight(this.target)) {
                    return Result.fail("invalid_position");
                }
            }
            if (!CompanionWork.allowed(level, this.mob, this.target)) {
                return Result.fail("not_allowed");
            }
        }
        if (this.placed) {
            return this.mob.onGround() || now - this.jumpedAt > 40 ? Result.ok() : null; // caindo em cima do bloco
        }
        if (!level.getBlockState(this.target).canBeReplaced() || level.getFluidState(this.target).is(FluidTags.LAVA)) {
            return Result.fail("occupied");
        }
        Vec3 c = Vec3.atCenterOf(this.target);
        this.mob.getLookControl().setLookAt(c.x, c.y, c.z);
        if (this.mob.getEyePosition().distanceTo(c) > REACH) {
            if (this.walker == null) {
                this.walker = new CompanionWalker(this.mob).to(this.target, 2.5, now);
            }
            if (this.walker.tick(level, now) == CompanionWalker.Status.FAILED) {
                return Result.fail("unreachable");
            }
            return null;
        }
        if (this.walker != null) {
            this.walker.stop();
            this.walker = null;
        }
        if (this.jumps > 0 || (this.mob.blockPosition().equals(this.target) && this.solid(level))) {
            return this.placeUnder(level, now, c);
        }
        if (this.placeAt < 0L) {
            this.placeAt = now + PLACE_DELAY;
            this.controller.playAuto("give", CompanionEntity.MODE_ONCE, 0);
            return null;
        }
        if (now < this.placeAt) {
            return null;
        }
        Direction look = this.mob.getDirection();
        Direction clicked = Direction.UP;
        if (this.position != null) {
            Direction chosen = this.face != null ? (supports(level, this.target, this.face) ? this.face : null)
                    : this.bestFace(level);
            if (this.face != null && chosen == null) {
                return Result.fail("no_support");
            }
            if (chosen != null) {
                clicked = chosen;
                // Tochas, placas, cabeças: a direção do "olhar" decide chão/parede/teto. O resto (escadas...) segue
                // virado para onde ele olha quando a face é de cima/baixo.
                if (chosen.getAxis().isHorizontal() || this.item instanceof StandingAndWallBlockItem) {
                    look = chosen.getOpposite();
                }
            }
        }
        if (!CompanionWork.placeBlock(level, this.mob, this.item, this.target, look, clicked)) {
            return Result.fail("cannot_place");
        }
        this.placed = true;
        if (this.pickUpAfter) {
            this.controller.rememberTemporary(this.target, this.item, now);
        }
        return Result.ok();
    }

    /** O bloco tem corpo (uma tocha no pé não precisa de pulo). */
    private boolean solid(ServerLevel level) {
        return this.item instanceof BlockItem b
                && !b.getBlock().defaultBlockState().getCollisionShape(level, this.target).isEmpty();
    }

    /** Torre: centraliza na coluna, pula e põe o bloco quando os pés passam do topo da célula. */
    private Result placeUnder(ServerLevel level, long now, Vec3 c) {
        Vec3 pos = this.mob.position();
        this.mob.getNavigation().stop();
        if (this.jumps > 0 && pos.y >= this.target.getY() + 1.0) {
            this.mob.setDeltaMovement(0.0, this.mob.getDeltaMovement().y, 0.0);
            if (!CompanionWork.placeBlock(level, this.mob, this.item, this.target, this.mob.getDirection(), Direction.UP)) {
                return Result.fail("cannot_place");
            }
            this.placed = true;
            if (this.pickUpAfter) {
                this.controller.rememberTemporary(this.target, this.item, now);
            }
            return null;
        }
        if (!this.mob.onGround() || (this.jumps > 0 && now - this.jumpedAt < 5)) {
            return null; // ainda subindo ou caindo
        }
        BlockPos head = this.target.above(2);
        if (!level.getBlockState(head).getCollisionShape(level, head).isEmpty()) {
            return Result.fail("no_space");
        }
        double dx = c.x - pos.x;
        double dz = c.z - pos.z;
        if (dx * dx + dz * dz > 0.04 && ++this.centering < 40) {
            this.mob.getMoveControl().setWantedPosition(c.x, this.target.getY(), c.z, 0.6);
            return null;
        }
        if (++this.jumps > MAX_JUMPS) {
            return Result.fail("cannot_place");
        }
        this.mob.getMoveControl().setWait();
        this.mob.setDeltaMovement(0.0, this.mob.getDeltaMovement().y, 0.0);
        this.mob.getJumpControl().jump();
        this.jumpedAt = now;
        return null;
    }

    /** O vizinho {@code pos - face} serve de apoio (não é ar nem substituível). */
    private static boolean supports(ServerLevel level, BlockPos pos, Direction face) {
        BlockState s = level.getBlockState(pos.relative(face.getOpposite()));
        return !s.isAir() && !s.canBeReplaced();
    }

    /** A melhor face de apoio: chão, paredes (a mais virada para os olhos dele primeiro), teto; null se nenhuma. */
    private Direction bestFace(ServerLevel level) {
        Vec3 eye = this.mob.getEyePosition();
        Vec3 center = Vec3.atCenterOf(this.target);
        List<Direction> order = new ArrayList<>();
        order.add(Direction.UP);
        List<Direction> sides = new ArrayList<>(List.of(Direction.NORTH, Direction.SOUTH, Direction.EAST, Direction.WEST));
        sides.sort((a, b) -> Double.compare(facing(eye, center, b), facing(eye, center, a)));
        order.addAll(sides);
        order.add(Direction.DOWN);
        for (Direction d : order) {
            if (supports(level, this.target, d)) {
                return d;
            }
        }
        return null;
    }

    /** Quanto a face {@code d} (vista da posição) aponta para os olhos. */
    private static double facing(Vec3 eye, Vec3 center, Direction d) {
        return eye.subtract(center).normalize().dot(d.getUnitVec3());
    }

    @Override
    protected void interruptWork(ServerLevel level) {
        if (this.walker != null) {
            this.walker.stop();
        }
    }

    @Override
    protected Map<String, Value> data() {
        Map<String, Value> d = new LinkedHashMap<>();
        d.put("block", ProtoValues.str(CompanionWork.id(this.item)));
        if (this.target != null) {
            d.put("position", ProtoValues.vec3(Vec3.atBottomCenterOf(this.target)));
        }
        d.put("placed", ProtoValues.bool(this.placed));
        if (this.face != null) {
            d.put("face", ProtoValues.str(this.face.getSerializedName()));
        }
        d.put("pick_up_after", ProtoValues.bool(this.pickUpAfter));
        return d;
    }
}
