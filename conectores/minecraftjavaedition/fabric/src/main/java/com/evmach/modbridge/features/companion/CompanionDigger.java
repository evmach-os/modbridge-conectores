package com.evmach.modbridge.features.companion;

import java.util.LinkedHashMap;
import java.util.Map;
import java.util.function.Predicate;
import net.minecraft.core.BlockPos;
import net.minecraft.core.component.DataComponents;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.entity.EquipmentSlot;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.component.Tool;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.entity.BlockEntity;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.phys.Vec3;

/**
 * Quebra UM bloco no tempo do jogador (protocolo 1.6: mesa de trabalho do craft; protocolo 1.8: a primitiva
 * {@code break_block}): põe na mão a ferramenta do TIPO do bloco ({@link CompanionWork#chooseTool}:
 * machado, picareta, pá, enxada, tesoura — nunca arma, nunca gasta) ou, sem ela, quebra com a mão vazia (o que
 * segurava vai para a mochila: {@link CompanionWork#freeMainHand}); balança o braço, mostra as rachaduras, gasta
 * durabilidade (só de ferramenta), solta os drops e, se pedido, recolhe o que caiu (filtro). Não anda: quem usa põe
 * o companheiro ao alcance antes. Quem usa chama {@link CompanionEntity#restoreWeapon} no fim do trabalho.
 */
final class CompanionDigger {
    enum Status { RUNNING, DONE, FAILED }

    /** Alcance (olho até o centro do bloco), um pouco acima do do jogador para blocos colados. */
    private static final double REACH = 5.0;
    private static final int BREAK_TIMEOUT = 20 * 45;
    private static final int COLLECT_DELAY = 3;
    private static final int SWING_INTERVAL = 10;
    private static final double COLLECT_RADIUS = 3.0;

    private final CompanionEntity mob;
    private final CompanionController controller;

    private BlockPos pos;
    private Block block;
    private boolean requireDrops;
    private Predicate<ItemStack> collect;
    private int toolChoice = CompanionWork.TOOL_NONE;
    private Item toolItem;
    private float progress;
    private int stage = -1;
    private long start;
    private long nextSwing;
    private long brokeAt = -1L;
    private BlockState broken;
    private boolean full;
    private String failReason = "";
    private String needed = "";
    /** Com a falha "protected": por que o bloco é protegido. */
    private CompanionBreakRules.Verdict protection = CompanionBreakRules.Verdict.OK;
    private final Map<String, Integer> collected = new LinkedHashMap<>();
    private final Map<String, Integer> dropped = new LinkedHashMap<>();

    CompanionDigger(CompanionEntity mob, CompanionController controller) {
        this.mob = mob;
        this.controller = controller;
    }

    /**
     * Começa a quebrar {@code pos}. {@code requireDrops}: bloco que só dá drop com a ferramenta certa e ele não
     * tem → falha "missing_tool" ({@link #needed()}). {@code collect}: o que recolher depois (null = nada).
     * false se já falhou (ver {@link #failReason()}).
     */
    boolean start(ServerLevel level, BlockPos pos, boolean requireDrops, boolean allowBuilding,
                  Predicate<ItemStack> collect, long now) {
        this.cancel(level);
        this.pos = pos.immutable();
        this.requireDrops = requireDrops;
        this.collect = collect;
        this.progress = 0.0F;
        this.stage = -1;
        this.start = now;
        this.nextSwing = now;
        this.brokeAt = -1L;
        this.broken = null;
        this.full = false;
        this.failReason = "";
        this.needed = "";
        this.protection = CompanionBreakRules.Verdict.OK;
        this.collected.clear();
        this.dropped.clear();
        BlockState state = level.getBlockState(pos);
        this.block = state.getBlock();
        if (state.isAir()) {
            this.brokeAt = now - COLLECT_DELAY; // nada a quebrar
            return true;
        }
        if (state.getDestroySpeed(level, pos) < 0.0F) {
            return this.fail("unbreakable");
        }
        if (state.hasBlockEntity()) {
            return this.fail("has_block_entity");
        }
        // A regra única: bloco do jogador, de construção, zona protegida ou colado numa construção, só quando o host pede.
        CompanionBreakRules.Verdict verdict = this.mob.breakRules().check(level, this.pos, state);
        if (!verdict.ok() && !(allowBuilding && this.mob.breakRules().mayOpen(level, this.pos, state))) {
            this.protection = verdict;
            return this.fail("protected");
        }
        return this.pickTool(state);
    }

    private boolean pickTool(BlockState state) {
        int choice = CompanionWork.chooseTool(this.mob, state);
        if (choice == CompanionWork.TOOL_MISSING) {
            if (this.requireDrops) {
                this.needed = CompanionWork.neededTool(state);
                return this.fail("missing_tool");
            }
            choice = CompanionWork.TOOL_NONE;
        }
        CompanionWork.equip(this.mob, choice);
        this.toolChoice = choice;
        this.toolItem = choice == CompanionWork.TOOL_NONE ? null : this.mob.getMainHandItem().getItem();
        return true;
    }

    private boolean fail(String reason) {
        this.failReason = reason;
        return false;
    }

    Status tick(ServerLevel level, long now) {
        if (!this.failReason.isEmpty()) {
            return Status.FAILED;
        }
        if (this.pos == null) {
            return Status.DONE;
        }
        if (this.brokeAt >= 0L) {
            if (now - this.brokeAt < COLLECT_DELAY) {
                return Status.RUNNING;
            }
            if (this.collect != null && this.broken != null) {
                this.full |= CompanionWork.collectDrops(level, this.mob, Vec3.atCenterOf(this.pos), COLLECT_RADIUS,
                        this.collect, this.collected);
            }
            return Status.DONE;
        }
        BlockState state = level.getBlockState(this.pos);
        if (state.getBlock() != this.block) {
            this.clearCrack(level);
            this.brokeAt = now - COLLECT_DELAY; // alguém quebrou ou trocou: não há mais o que fazer
            return Status.RUNNING;
        }
        Vec3 c = Vec3.atCenterOf(this.pos);
        if (this.mob.getEyePosition().distanceToSqr(c) > REACH * REACH) {
            this.clearCrack(level);
            this.fail("out_of_reach");
            return Status.FAILED;
        }
        ItemStack tool = ItemStack.EMPTY;
        if (this.toolChoice != CompanionWork.TOOL_NONE) {
            tool = this.mob.getMainHandItem();
            if (tool.isEmpty() || tool.getItem() != this.toolItem) {
                // a ferramenta quebrou ou saiu da mão: escolhe outra (o progresso continua)
                if (!this.pickTool(state)) {
                    this.clearCrack(level);
                    return Status.FAILED;
                }
                tool = this.toolChoice == CompanionWork.TOOL_NONE ? ItemStack.EMPTY : this.mob.getMainHandItem();
            }
        }
        if (now - this.start > BREAK_TIMEOUT) {
            this.clearCrack(level);
            this.fail("timeout");
            return Status.FAILED;
        }
        this.mob.getLookControl().setLookAt(c.x, c.y, c.z);
        if (now >= this.nextSwing) {
            this.controller.playAuto("attack", CompanionEntity.MODE_ONCE, 0);
            this.nextSwing = now + SWING_INTERVAL;
        }
        this.progress += CompanionWork.progressPerTick(this.mob, level, this.pos, state, tool);
        if (this.progress >= 1.0F) {
            this.breakNow(level, now, state, tool);
            return this.failReason.isEmpty() ? Status.RUNNING : Status.FAILED;
        }
        int st = Math.max(0, Math.min(9, (int) (this.progress * 10.0F)));
        if (st != this.stage) {
            level.destroyBlockProgress(this.mob.getId(), this.pos, st);
            this.stage = st;
        }
        return Status.RUNNING;
    }

    private void breakNow(ServerLevel level, long now, BlockState state, ItemStack tool) {
        this.clearCrack(level);
        float hardness = state.getDestroySpeed(level, this.pos);
        if (!level.destroyBlock(this.pos, false, this.mob)) {
            this.fail("not_broken");
            return;
        }
        // Drops com a ferramenta (fortuna/toque de seda) e a experiência, como o jogador (Block.dropResources), anotando
        // o que caiu (o "drop" do break_block).
        for (ItemStack drop : Block.getDrops(state, level, this.pos, (BlockEntity) null, this.mob, tool)) {
            if (!drop.isEmpty()) {
                this.dropped.merge(CompanionEvents.itemId(drop), drop.getCount(), Integer::sum);
                Block.popResource(level, this.pos, drop);
            }
        }
        state.spawnAfterBreak(level, this.pos, tool, true, this.mob);
        if (!tool.isEmpty() && hardness != 0.0F) {
            Tool component = tool.get(DataComponents.TOOL);
            int damage = component == null ? 0 : component.damagePerBlock();
            if (damage > 0) {
                tool.hurtAndBreak(damage, this.mob, EquipmentSlot.MAINHAND);
            }
        }
        this.broken = state;
        this.brokeAt = now;
    }

    /** Para de quebrar (tira as rachaduras). */
    void cancel(ServerLevel level) {
        this.clearCrack(level);
    }

    private void clearCrack(ServerLevel level) {
        if (this.pos != null && this.stage >= 0) {
            level.destroyBlockProgress(this.mob.getId(), this.pos, -1);
        }
        this.stage = -1;
    }

    BlockPos pos() {
        return this.pos;
    }

    /** O estado do bloco que ELE quebrou (null se já estava vazio ou outro quebrou). */
    BlockState broken() {
        return this.broken;
    }

    /** O que recolheu ("id" -> quantidade). */
    Map<String, Integer> collected() {
        return this.collected;
    }

    /** O que caiu ao quebrar ("id" -> quantidade), recolhido ou não. */
    Map<String, Integer> dropped() {
        return this.dropped;
    }

    /** A ferramenta usada (null = a mão). */
    Item tool() {
        return this.toolItem;
    }

    /** Algo não coube na mochila. */
    boolean full() {
        return this.full;
    }

    String failReason() {
        return this.failReason;
    }

    /** Por que o bloco é protegido, com a falha {@code protected}. */
    CompanionBreakRules.Verdict protection() {
        return this.protection;
    }

    /** Ferramenta que faltou ("stone_pickaxe"), com {@code missing_tool}. */
    String needed() {
        return this.needed;
    }
}
