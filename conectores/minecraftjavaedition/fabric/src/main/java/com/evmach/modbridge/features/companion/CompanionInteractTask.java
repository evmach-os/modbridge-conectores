package com.evmach.modbridge.features.companion;

import com.evmach.modbridge.core.Capabilities;
import com.evmach.modbridge.features.util.ProtoValues;
import com.evmach.modbridge.protocol.v1.Value;
import com.evmach.modbridge.server.EntityMapper;
import com.evmach.modbridge.server.Interactables;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.sounds.SoundEvent;
import net.minecraft.sounds.SoundEvents;
import net.minecraft.sounds.SoundSource;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.ai.navigation.PathNavigation;
import net.minecraft.world.level.block.BarrelBlock;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.ButtonBlock;
import net.minecraft.world.level.block.ChestBlock;
import net.minecraft.world.level.block.DoorBlock;
import net.minecraft.world.level.block.EnderChestBlock;
import net.minecraft.world.level.block.FenceGateBlock;
import net.minecraft.world.level.block.LeverBlock;
import net.minecraft.world.level.block.ShulkerBoxBlock;
import net.minecraft.world.level.block.TrapDoorBlock;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.gameevent.GameEvent;
import net.minecraft.world.level.pathfinder.Path;
import net.minecraft.world.phys.Vec3;

/**
 * Ação {@code interact} (protocolo 1.9, capacidade {@code companion.interact}, CONTRACTS.md §22.2): anda até o objeto
 * (navegação do jogo, sem cavar nem construir) e o usa como um jogador faria com o clique direito. Blocos: porta,
 * alçapão, portão (abre se fechado, fecha se aberto), alavanca (liga/desliga), botão (aperta) e contêiner (baú, barril,
 * baú do ender, caixa de shulker: abre a tampa por ~1,5 s e fecha; não mexe no conteúdo). Entidade: chega perto, olha e
 * acena ({@code kind} "npc" para mobs, "other" para o resto) — o Minecraft não tem "usar" uma entidade sem jogador.
 *
 * <p>O alvo é resolvido na hora do comando ({@code CompanionTaskCommands}; tipos em {@link Interactables}); a tarefa
 * só anda e usa. Fim
 * ({@code companion.action_finished}, action "interact"): {@code target} (id da entidade ou a posição do bloco),
 * {@code kind} ({@code door}, {@code trapdoor}, {@code gate}, {@code lever}, {@code button}, {@code container},
 * {@code npc}, {@code other}), {@code state} ({@code open}/{@code closed}/{@code on}/{@code off}, quando faz sentido) e
 * {@code block}. Falhas: {@code not_found} (sumiu/trocou no caminho), {@code unreachable} (sem caminho a pé),
 * {@code locked} (porta/alçapão de ferro), {@code timeout}, {@code interrupted}.
 */
final class CompanionInteractTask extends CompanionTask {
    private static final int TIMEOUT_TICKS = 20 * 30;
    private static final int REPATH_TICKS = 20;
    /** Tentativas seguidas sem caminho (ou sem chegar) até desistir com "unreachable". */
    private static final int MAX_PATH_FAILURES = 5;
    /** Tampa do contêiner aberta por isto (ticks) antes de fechar. */
    private static final int CONTAINER_OPEN_TICKS = 30;
    /** Evento de bloco que abre/fecha a tampa (ChestBlock.EVENT_SET_OPEN_COUNT; vale também no ender e no shulker). */
    private static final int LID_EVENT = 1;

    /** Alvo resolvido: um bloco ({@code pos}) ou uma entidade ({@code entity}), e o tipo dele. */
    record Target(BlockPos pos, Entity entity, String kind) {
    }

    private final Target target;
    private final double reach = Capabilities.COMPANION_INTERACT_REACH;
    private boolean acted;
    private int repathCooldown;
    private int pathFailures;
    private long closeAt = -1L;
    private String state = "";
    private String blockId = "";

    CompanionInteractTask(CompanionEntity mob, CompanionController controller, Target target) {
        super(mob, controller, "interact");
        this.target = target;
        if (target.pos() != null) {
            this.blockId = CompanionWork.id(mob.level().getBlockState(target.pos()).getBlock());
        }
    }

    @Override
    int timeoutTicks() {
        return TIMEOUT_TICKS;
    }

    // ================================================================== alvo

    /**
     * O objeto mais perto à frente dele (alvo vazio): blocos que ele sabe usar a até
     * {@link Capabilities#COMPANION_INTERACT_SEARCH_RADIUS} m, na frente (até ~100° para cada lado do olhar). null se
     * nenhum.
     */
    static Target nearestInFront(ServerLevel level, CompanionEntity mob) {
        double r = Capabilities.COMPANION_INTERACT_SEARCH_RADIUS;
        Vec3 eye = mob.getEyePosition();
        Vec3 look = Vec3.directionFromRotation(0.0F, mob.getYHeadRot());
        BlockPos base = mob.blockPosition();
        int ri = (int) Math.ceil(r);
        Target best = null;
        double bestD = Double.MAX_VALUE;
        for (BlockPos p : BlockPos.betweenClosed(base.offset(-ri, -2, -ri), base.offset(ri, 3, ri))) {
            Vec3 c = Vec3.atCenterOf(p);
            double d = c.distanceTo(eye);
            if (d > r || d >= bestD) {
                continue;
            }
            Vec3 to = new Vec3(c.x - eye.x, 0.0, c.z - eye.z);
            if (to.lengthSqr() > 0.25 && to.normalize().dot(look) < -0.2) {
                continue; // atrás dele
            }
            String kind = Interactables.kindOf(level, p, level.getBlockState(p));
            if (kind != null) {
                best = new Target(p.immutable(), null, kind);
                bestD = d;
            }
        }
        return best;
    }

    // ================================================================== tick

    @Override
    protected Result work(ServerLevel level, long now) {
        if (this.acted) {
            // Contêiner: espera a tampa aberta e fecha.
            if (this.closeAt >= 0L && now >= this.closeAt) {
                this.closeContainer(level);
                return Result.ok();
            }
            return null;
        }
        Vec3 aim;
        if (this.target.entity() != null) {
            Entity e = this.target.entity();
            if (!e.isAlive() || e.isRemoved() || e.level() != this.mob.level()) {
                return Result.fail("not_found");
            }
            aim = e.getBoundingBox().getCenter();
        } else {
            BlockState s = level.getBlockState(this.target.pos());
            if (!this.target.kind().equals(Interactables.kindOf(level, this.target.pos(), s))) {
                return Result.fail("not_found"); // quebraram/trocaram o bloco no caminho
            }
            aim = Vec3.atCenterOf(this.target.pos());
        }
        this.mob.getLookControl().setLookAt(aim.x, aim.y, aim.z);
        if (this.mob.getEyePosition().distanceTo(aim) <= this.reach) {
            this.mob.getNavigation().stop();
            return this.act(level, now);
        }
        this.step("indo", "Indo até o objeto (" + this.target.kind() + ")", -1.0);
        PathNavigation nav = this.mob.getNavigation();
        if (--this.repathCooldown > 0 && !nav.isDone() && !nav.isStuck()) {
            return null;
        }
        this.repathCooldown = REPATH_TICKS;
        Path path = this.target.entity() != null ? nav.createPath(this.target.entity(), 1)
                : nav.createPath(this.target.pos(), 1);
        if (path == null || !path.canReach()) {
            // Sem caminho (ou só um trecho): tenta de novo; seguidas vezes = "unreachable".
            if (++this.pathFailures >= MAX_PATH_FAILURES) {
                return Result.fail("unreachable");
            }
            if (path == null) {
                return null;
            }
        } else {
            this.pathFailures = 0;
        }
        nav.moveTo(path, 1.0);
        return null;
    }

    /** Usa o objeto (já ao alcance). null enquanto continua (contêiner aberto), senão o fim. */
    private Result act(ServerLevel level, long now) {
        this.acted = true;
        if (this.target.entity() != null) {
            this.controller.playAuto(Interactables.NPC.equals(this.target.kind()) ? "wave" : "give", CompanionEntity.MODE_ONCE, 0);
            return Result.ok();
        }
        BlockPos pos = this.target.pos();
        BlockState s = level.getBlockState(pos);
        this.controller.playAuto("give", CompanionEntity.MODE_ONCE, 0);
        if (Interactables.isLocked(s)) {
            return Result.fail("locked");
        }
        switch (this.target.kind()) {
            case Interactables.DOOR -> {
                DoorBlock door = (DoorBlock) s.getBlock();
                boolean open = !door.isOpen(s);
                door.setOpen(this.mob, level, s, pos, open);
                this.state = open ? "open" : "closed";
            }
            case Interactables.TRAPDOOR -> {
                boolean open = !s.getValue(TrapDoorBlock.OPEN);
                level.setBlock(pos, s.setValue(TrapDoorBlock.OPEN, open), Block.UPDATE_CLIENTS);
                this.sound(level, pos, open ? SoundEvents.WOODEN_TRAPDOOR_OPEN : SoundEvents.WOODEN_TRAPDOOR_CLOSE);
                level.gameEvent(this.mob, open ? GameEvent.BLOCK_OPEN : GameEvent.BLOCK_CLOSE, pos);
                this.state = open ? "open" : "closed";
            }
            case Interactables.GATE -> {
                boolean open = !s.getValue(FenceGateBlock.OPEN);
                BlockState next = s.setValue(FenceGateBlock.OPEN, open);
                if (open) {
                    // Como o vanilla: o portão abre para longe de quem abre.
                    Direction dir = this.mob.getDirection();
                    if (s.getValue(FenceGateBlock.FACING) == dir.getOpposite()) {
                        next = next.setValue(FenceGateBlock.FACING, dir);
                    }
                }
                level.setBlock(pos, next, Block.UPDATE_CLIENTS | Block.UPDATE_IMMEDIATE);
                this.sound(level, pos, open ? SoundEvents.FENCE_GATE_OPEN : SoundEvents.FENCE_GATE_CLOSE);
                level.gameEvent(this.mob, open ? GameEvent.BLOCK_OPEN : GameEvent.BLOCK_CLOSE, pos);
                this.state = open ? "open" : "closed";
            }
            case Interactables.LEVER -> {
                ((LeverBlock) s.getBlock()).pull(s, level, pos, null);
                this.state = level.getBlockState(pos).getValue(LeverBlock.POWERED) ? "on" : "off";
            }
            case Interactables.BUTTON -> {
                if (!s.getValue(ButtonBlock.POWERED)) {
                    ((ButtonBlock) s.getBlock()).press(s, level, pos, null);
                }
                this.state = "on";
            }
            case Interactables.CONTAINER -> {
                this.openContainer(level, pos, s);
                this.closeAt = now + CONTAINER_OPEN_TICKS;
                this.state = "open";
                this.step("abrindo", "Abrindo " + this.blockId, -1.0);
                return null;
            }
            default -> {
                return Result.fail("not_found");
            }
        }
        return Result.ok();
    }

    // ================================================================== contêiner

    private void openContainer(ServerLevel level, BlockPos pos, BlockState s) {
        Block b = s.getBlock();
        if (b instanceof BarrelBlock) {
            level.setBlock(pos, s.setValue(BarrelBlock.OPEN, true), Block.UPDATE_ALL);
            this.sound(level, pos, SoundEvents.BARREL_OPEN);
        } else if (b instanceof ChestBlock chest) {
            level.blockEvent(pos, b, LID_EVENT, 1);
            this.sound(level, pos, chest.getOpenChestSound());
        } else if (b instanceof EnderChestBlock) {
            level.blockEvent(pos, b, LID_EVENT, 1);
            this.sound(level, pos, SoundEvents.ENDER_CHEST_OPEN);
        } else if (b instanceof ShulkerBoxBlock) {
            level.blockEvent(pos, b, LID_EVENT, 1);
            this.sound(level, pos, SoundEvents.SHULKER_BOX_OPEN);
        }
        level.gameEvent(this.mob, GameEvent.CONTAINER_OPEN, pos);
    }

    private void closeContainer(ServerLevel level) {
        if (this.closeAt < 0L) {
            return;
        }
        this.closeAt = -1L;
        BlockPos pos = this.target.pos();
        BlockState s = level.getBlockState(pos);
        Block b = s.getBlock();
        if (b instanceof BarrelBlock) {
            level.setBlock(pos, s.setValue(BarrelBlock.OPEN, false), Block.UPDATE_ALL);
            this.sound(level, pos, SoundEvents.BARREL_CLOSE);
        } else if (b instanceof ChestBlock chest) {
            level.blockEvent(pos, b, LID_EVENT, 0);
            this.sound(level, pos, chest.getCloseChestSound());
        } else if (b instanceof EnderChestBlock) {
            level.blockEvent(pos, b, LID_EVENT, 0);
            this.sound(level, pos, SoundEvents.ENDER_CHEST_CLOSE);
        } else if (b instanceof ShulkerBoxBlock) {
            level.blockEvent(pos, b, LID_EVENT, 0);
            this.sound(level, pos, SoundEvents.SHULKER_BOX_CLOSE);
        }
        level.gameEvent(this.mob, GameEvent.CONTAINER_CLOSE, pos);
        this.state = "closed";
    }

    private void sound(ServerLevel level, BlockPos pos, SoundEvent sound) {
        level.playSound(null, pos, sound, SoundSource.BLOCKS, 0.8F, level.getRandom().nextFloat() * 0.1F + 0.9F);
    }

    // ================================================================== fim

    @Override
    protected void interruptWork(ServerLevel level) {
        this.closeContainer(level); // interrompido com a tampa aberta: fecha
        this.mob.getNavigation().stop();
    }

    @Override
    protected Map<String, Value> data() {
        Map<String, Value> d = new LinkedHashMap<>();
        if (this.target.entity() != null) {
            d.put("target", ProtoValues.str(EntityMapper.ref(this.target.entity()).getId()));
        } else {
            BlockPos p = this.target.pos();
            d.put("target", ProtoValues.vec3(new Vec3(p.getX(), p.getY(), p.getZ())));
            d.put("block", ProtoValues.str(this.blockId));
        }
        d.put("kind", ProtoValues.str(this.target.kind()));
        // Complemento do 1.9: o que foi pego/obtido ("id xN"). No Minecraft a companheira não mexe no conteúdo.
        d.put("items", ProtoValues.strList(List.of()));
        if (!this.state.isEmpty()) {
            d.put("state", ProtoValues.str(this.state));
        }
        return d;
    }
}
