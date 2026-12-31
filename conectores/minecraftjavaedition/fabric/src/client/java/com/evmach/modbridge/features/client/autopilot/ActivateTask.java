package com.evmach.modbridge.features.client.autopilot;

import java.util.List;
import java.util.Map;
import java.util.UUID;

import com.evmach.modbridge.core.Values;
import com.evmach.modbridge.protocol.v1.Value;
import com.evmach.modbridge.server.Interactables;

import net.minecraft.client.multiplayer.MultiPlayerGameMode;
import net.minecraft.core.BlockPos;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.world.InteractionHand;
import net.minecraft.world.InteractionResult;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.level.ClipContext;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.phys.BlockHitResult;
import net.minecraft.world.phys.EntityHitResult;
import net.minecraft.world.phys.HitResult;
import net.minecraft.world.phys.Vec3;

/**
 * {@code activate} (protocolo 1.9, CONTRACTS.md §22.2): mira suave e clique direito ({@code MultiPlayerGameMode#useItemOn}
 * no bloco ou {@code #interact} na entidade), como uma pessoa apertando o botão de usar. Alvo: {@code entity_id}, senão
 * {@code position} (o bloco), senão o que está na mira agora. Não anda: fora do alcance do jogador termina com
 * {@code too_far} (o host leva o jogador até lá com o walk). Não agacha (agachado, o clique colocaria o item da mão).
 *
 * <p>Ação longa: responde na hora e termina com {@code player.task_finished} (action "activate") logo depois do clique
 * (sem esperar o servidor: um baú abre a tela, e tela aberta encerraria a ação). Fim: {@code target} (id ou posição),
 * {@code kind} ({@code door}, {@code trapdoor}, {@code gate}, {@code lever}, {@code button}, {@code container},
 * {@code npc}, {@code other}), {@code state} (o previsto pelo cliente: {@code open}/{@code closed}/{@code on}/{@code off})
 * e {@code block}. Falhas: {@code not_found}, {@code too_far}, {@code unreachable} (outro bloco na frente),
 * {@code locked} (porta/alçapão de ferro), {@code rejected} (o jogo não usou), {@code not_loaded}, {@code timeout},
 * {@code interrupted}, {@code screen_open}.
 */
final class ActivateTask extends AutopilotTask {
    /** Sem assentar a mira em isto (ticks), termina com "timeout". */
    private static final int AIM_TIMEOUT_TICKS = 40;

    private final String entityArg;
    private final BlockPos posArg;

    private Entity entity;
    private BlockPos pos;
    private BlockHitResult blockHit;
    private Vec3 aimPoint;
    private String kind = Interactables.OTHER;
    private String state = "";
    private String blockId = "";
    private int ticks;

    ActivateTask(long requestId, String entityId, BlockPos position) {
        super("activate", requestId);
        // Complemento do 1.9: o id "block:x,y,z" do World.GetObjects vale como a posição do bloco.
        BlockPos byId = Interactables.parseBlockId(entityId);
        this.entityArg = byId != null || entityId == null ? "" : entityId.trim();
        this.posArg = byId != null ? byId : position == null ? null : position.immutable();
    }

    @Override
    Outcome begin(Pilot pilot) {
        if (pilot.minecraft.gameMode == null) {
            return Outcome.fail("no_game_mode");
        }
        Vec3 eye = pilot.player.getEyePosition();
        if (!entityArg.isEmpty()) {
            entity = findEntity(pilot, entityArg);
            if (entity == null || entity == pilot.player) {
                return Outcome.fail("not_found");
            }
        } else if (posArg != null) {
            if (!pilot.level.isLoaded(posArg)) {
                return Outcome.fail("not_loaded");
            }
            if (pilot.level.getBlockState(posArg).isAir()) {
                return Outcome.fail("not_found");
            }
            pos = posArg;
        } else {
            HitResult hit = pilot.minecraft.hitResult;
            if (hit instanceof EntityHitResult eh) {
                entity = eh.getEntity();
            } else if (hit instanceof BlockHitResult bh && hit.getType() == HitResult.Type.BLOCK) {
                pos = bh.getBlockPos().immutable();
                blockHit = bh;
            } else {
                return Outcome.fail("not_found");
            }
        }
        if (entity != null) {
            kind = Interactables.kindOf(entity);
            if (!pilot.player.isWithinEntityInteractionRange(entity, 0.0)) {
                return Outcome.fail("too_far");
            }
            aimPoint = entity.getBoundingBox().getCenter();
        } else {
            BlockState s = pilot.level.getBlockState(pos);
            blockId = BuiltInRegistries.BLOCK.getKey(s.getBlock()).toString();
            String k = Interactables.kindOf(pilot.level, pos, s);
            kind = k == null ? Interactables.OTHER : k;
            if (Interactables.isLocked(s)) {
                return Outcome.fail("locked");
            }
            if (!pilot.player.isWithinBlockInteractionRange(pos, 0.0)) {
                return Outcome.fail("too_far");
            }
            if (blockHit == null) {
                // A face à vista: o raio dos olhos ao centro do bloco tem de bater nele.
                BlockHitResult clip = pilot.level.clip(new ClipContext(eye, Vec3.atCenterOf(pos),
                        ClipContext.Block.OUTLINE, ClipContext.Fluid.NONE, pilot.player));
                if (clip.getType() != HitResult.Type.BLOCK || !clip.getBlockPos().equals(pos)) {
                    return Outcome.fail("unreachable").with("detail", Values.of("obstructed"));
                }
                blockHit = clip;
            }
            aimPoint = blockHit.getLocation();
        }
        pilot.aim.lookAt(pilot.player, aimPoint);
        return null;
    }

    private static Entity findEntity(Pilot pilot, String id) {
        try {
            return pilot.level.getEntity(UUID.fromString(id));
        } catch (IllegalArgumentException e) {
            for (Entity p : pilot.level.players()) {
                if (p.getName().getString().equals(id)) {
                    return p;
                }
            }
            return null;
        }
    }

    @Override
    Outcome tick(Pilot pilot) {
        ticks++;
        MultiPlayerGameMode gameMode = pilot.minecraft.gameMode;
        if (gameMode == null) {
            return Outcome.fail("no_game_mode");
        }
        pilot.controls.halt();
        pilot.controls.sneak = false;
        if (entity != null) {
            if (!entity.isAlive() || entity.isRemoved()) {
                return Outcome.fail("not_found");
            }
            aimPoint = entity.getBoundingBox().getCenter();
            pilot.aim.lookAt(pilot.player, aimPoint);
        }
        if (!pilot.aim.settled(pilot.player) || pilot.player.isShiftKeyDown()) {
            return ticks > AIM_TIMEOUT_TICKS ? Outcome.fail("timeout") : null;
        }
        return entity != null ? useOnEntity(pilot, gameMode) : useOnBlock(pilot, gameMode);
    }

    private Outcome useOnBlock(Pilot pilot, MultiPlayerGameMode gameMode) {
        if (pilot.level.getBlockState(pos).isAir()) {
            return Outcome.fail("not_found");
        }
        for (InteractionHand hand : InteractionHand.values()) {
            InteractionResult result = gameMode.useItemOn(pilot.player, hand, blockHit);
            if (result instanceof InteractionResult.Success success) {
                swing(pilot, hand, success);
                state = Interactables.stateOf(pilot.level.getBlockState(pos));
                if (state.isEmpty() && Interactables.CONTAINER.equals(kind)) {
                    state = "open"; // a tela do contêiner abre quando o servidor responder
                }
                return Outcome.ok();
            }
            if (result instanceof InteractionResult.Fail) {
                break;
            }
        }
        return Outcome.fail("rejected");
    }

    private Outcome useOnEntity(Pilot pilot, MultiPlayerGameMode gameMode) {
        if (!pilot.player.isWithinEntityInteractionRange(entity, 0.0)) {
            return Outcome.fail("too_far");
        }
        EntityHitResult hit = new EntityHitResult(entity, aimPoint);
        for (InteractionHand hand : InteractionHand.values()) {
            InteractionResult result = gameMode.interact(pilot.player, entity, hit, hand);
            if (result instanceof InteractionResult.Success success) {
                swing(pilot, hand, success);
                return Outcome.ok();
            }
            if (result instanceof InteractionResult.Fail) {
                break;
            }
        }
        return Outcome.fail("rejected");
    }

    private static void swing(Pilot pilot, InteractionHand hand, InteractionResult.Success success) {
        // Como o vanilla (e o PlaceTask): o cliente anima o braço quando a ação é prevista aqui.
        if (success.swingSource() == InteractionResult.SwingSource.PREDICTED) {
            pilot.player.swing(hand, pilot.player.getItemInHand(hand).getInteractAnimation(), false);
        }
    }

    @Override
    void describeEnd(Pilot pilot, Map<String, Value> data) {
        if (entity != null) {
            data.put("target", Values.of(entity.getStringUUID()));
        } else if (pos != null) {
            data.put("target", Pilot.blockPos(pos));
            data.put("block", Values.of(blockId));
        }
        data.put("kind", Values.of(kind));
        // Complemento do 1.9: o que foi pego/obtido ("id xN"); o clique direito do Minecraft não pega nada sozinho.
        data.put("items", Values.ofStrings(List.of()));
        if (!state.isEmpty()) {
            data.put("state", Values.of(state));
        }
    }
}
