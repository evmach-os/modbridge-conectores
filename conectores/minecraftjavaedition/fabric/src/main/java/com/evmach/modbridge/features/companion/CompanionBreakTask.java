package com.evmach.modbridge.features.companion;

import com.evmach.modbridge.features.util.ProtoValues;
import com.evmach.modbridge.protocol.v1.Value;
import java.util.LinkedHashMap;
import java.util.Map;
import net.minecraft.core.BlockPos;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.phys.Vec3;

/**
 * Ação {@code break_block} (protocolo 1.8, capacidade {@code companion.dig}): quebra UM bloco, como um jogador, com o
 * {@link CompanionDigger} (ferramenta do tipo do bloco, tempo de quebra do jogo, rachaduras, durabilidade, drops e,
 * com {@code collect}, recolhe o que caiu). Não anda nem escolhe o bloco: fora do alcance ({@value #REACH} m dos olhos
 * ao centro do bloco) termina com {@code too_far}. Antes de começar: permissões do dono (borda, proteção do spawn,
 * aventura) e a regra única de quebra ({@code protected}), lava/água por cima ({@code unsafe}).
 *
 * <p>Fim ({@code companion.action_finished}, action "break_block"): {@code block}, {@code position} (canto do bloco,
 * coordenadas inteiras), {@code drop} ("id xN" do que caiu), {@code collected}, {@code tool} ("" = a mão). Falhas:
 * no_block, too_far, missing_tool (+ needed), protected (+ protection), unbreakable, unsafe (+ danger),
 * inventory_full, timeout, interrupted.
 */
final class CompanionBreakTask extends CompanionTask {
    /** Alcance: o mesmo do {@link CompanionDigger} (um pouco acima do do jogador, para blocos colados). */
    static final double REACH = 5.0;

    private final BlockPos pos;
    private final boolean collect;
    /** Só abrir passagem: vale quebrar sem a ferramenta certa (sem drop). */
    private final boolean anyTool;
    /** O host pediu para poder abrir uma construção ({@link CompanionBreakRules#mayOpen}). */
    private final boolean allowBuilding;
    private final CompanionDigger digger;
    private boolean started;
    private Block block;
    private boolean collectedAny;

    CompanionBreakTask(CompanionEntity mob, CompanionController controller, BlockPos pos, boolean collect,
                       boolean anyTool, boolean allowBuilding) {
        super(mob, controller, "break_block");
        this.pos = pos.immutable();
        this.collect = collect;
        this.anyTool = anyTool;
        this.allowBuilding = allowBuilding;
        this.digger = new CompanionDigger(mob, controller);
    }

    @Override
    int timeoutTicks() {
        return 20 * 50; // o digger desiste aos 45 s; a folga cobre a coleta
    }

    @Override
    protected Result work(ServerLevel level, long now) {
        if (!this.started) {
            this.started = true;
            BlockState state = level.getBlockState(this.pos);
            this.block = state.getBlock();
            if (state.isAir()) {
                return Result.fail("no_block");
            }
            if (this.mob.getEyePosition().distanceTo(Vec3.atCenterOf(this.pos)) > REACH) {
                return Result.fail("too_far");
            }
            if (!CompanionWork.allowed(level, this.mob, this.pos)) {
                return Result.fail("protected", one("protection", "not_allowed"));
            }
            if (!CompanionWork.safeToBreak(level, this.pos, false)) {
                return Result.fail("unsafe", one("danger", CompanionWork.danger(level, this.pos)));
            }
            if (!this.digger.start(level, this.pos, !this.anyTool, this.allowBuilding, this.collect ? s -> true : null, now)) {
                return this.failure();
            }
            this.step("quebrando", "Quebrando " + CompanionWork.id(this.block), 0.0);
        }
        CompanionDigger.Status s = this.digger.tick(level, now);
        if (s == CompanionDigger.Status.FAILED) {
            return this.failure();
        }
        if (s == CompanionDigger.Status.RUNNING) {
            return null;
        }
        if (this.digger.broken() == null) {
            return Result.fail("no_block"); // outro quebrou (ou trocou) o bloco antes dele
        }
        this.collectedAny = !this.digger.collected().isEmpty();
        return this.digger.full() ? Result.fail("inventory_full") : Result.ok();
    }

    private Result failure() {
        String reason = this.digger.failReason();
        return switch (reason) {
            case "out_of_reach" -> Result.fail("too_far");
            case "missing_tool" -> Result.fail("missing_tool", one("needed", this.digger.needed()));
            case "protected" -> Result.fail("protected", one("protection", this.digger.protection().id));
            case "has_block_entity" -> Result.fail("protected", one("protection", "block_entity"));
            default -> Result.fail(reason.isEmpty() ? "interrupted" : reason);
        };
    }

    private static Map<String, Value> one(String key, String value) {
        Map<String, Value> d = new LinkedHashMap<>();
        d.put(key, ProtoValues.str(value));
        return d;
    }

    @Override
    protected void interruptWork(ServerLevel level) {
        this.digger.cancel(level);
    }

    @Override
    protected void cleanup(ServerLevel level) {
        this.mob.restoreWeapon();
    }

    @Override
    protected Map<String, Value> data() {
        Map<String, Value> d = new LinkedHashMap<>();
        d.put("block", ProtoValues.str(this.block == null ? "" : CompanionWork.id(this.block)));
        d.put("position", ProtoValues.vec3(new Vec3(this.pos.getX(), this.pos.getY(), this.pos.getZ())));
        d.put("drop", ProtoValues.str(String.join(", ", CompanionWork.countList(this.digger.dropped()))));
        d.put("collected", ProtoValues.bool(this.collectedAny));
        d.put("tool", ProtoValues.str(this.digger.tool() == null ? "" : CompanionWork.id(this.digger.tool())));
        return d;
    }
}
