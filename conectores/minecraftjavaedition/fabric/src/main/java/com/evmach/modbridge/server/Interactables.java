package com.evmach.modbridge.server;

import net.minecraft.core.BlockPos;
import net.minecraft.world.Container;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.Mob;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.block.BarrelBlock;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.ButtonBlock;
import net.minecraft.world.level.block.ChestBlock;
import net.minecraft.world.level.block.DoorBlock;
import net.minecraft.world.level.block.EnderChestBlock;
import net.minecraft.world.level.block.FenceGateBlock;
import net.minecraft.world.level.block.LeverBlock;
import net.minecraft.world.level.block.ShulkerBoxBlock;
import net.minecraft.world.level.block.TrapDoorBlock;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.properties.BlockStateProperties;

/**
 * Vocabulário do protocolo 1.9 para "ativar" um objeto (CONTRACTS.md §22.2), comum ao {@code interact} do companheiro
 * (servidor) e ao {@code activate} do jogador (cliente): o {@code kind} de um bloco/entidade e o {@code state} dele.
 * Só classifica — não decide nada.
 */
public final class Interactables {
    public static final String DOOR = "door";
    public static final String TRAPDOOR = "trapdoor";
    public static final String GATE = "gate";
    public static final String LEVER = "lever";
    public static final String BUTTON = "button";
    public static final String CONTAINER = "container";
    public static final String NPC = "npc";
    public static final String OTHER = "other";

    /** Complemento do 1.9: prefixo do id de objeto que é um bloco ({@code "block:x,y,z"}, World.GetObjects). */
    public static final String BLOCK_ID_PREFIX = "block:";

    private Interactables() {
    }

    /** Complemento do 1.9: id de objeto de um bloco ({@code "block:x,y,z"}), aceito pelo interact/activate. */
    public static String blockId(BlockPos pos) {
        return BLOCK_ID_PREFIX + pos.getX() + "," + pos.getY() + "," + pos.getZ();
    }

    /** Complemento do 1.9: lê {@code "block:x,y,z"}; null se não for um id de bloco. */
    public static BlockPos parseBlockId(String id) {
        if (id == null) {
            return null;
        }
        String t = id.trim();
        if (!t.startsWith(BLOCK_ID_PREFIX)) {
            return null;
        }
        String[] parts = t.substring(BLOCK_ID_PREFIX.length()).split(",");
        if (parts.length != 3) {
            return null;
        }
        try {
            return new BlockPos(Integer.parseInt(parts[0].trim()), Integer.parseInt(parts[1].trim()),
                    Integer.parseInt(parts[2].trim()));
        } catch (NumberFormatException e) {
            return null;
        }
    }

    /**
     * {@code kind} de um bloco que se usa com o clique direito: porta, alçapão, portão, alavanca, botão ou contêiner
     * (baú, barril, baú do ender, caixa de shulker e outros blocos com inventário); null se não for nenhum deles.
     */
    public static String kindOf(Level level, BlockPos pos, BlockState state) {
        Block b = state.getBlock();
        if (b instanceof DoorBlock) {
            return DOOR;
        }
        if (b instanceof TrapDoorBlock) {
            return TRAPDOOR;
        }
        if (b instanceof FenceGateBlock) {
            return GATE;
        }
        if (b instanceof LeverBlock) {
            return LEVER;
        }
        if (b instanceof ButtonBlock) {
            return BUTTON;
        }
        if (b instanceof ChestBlock || b instanceof EnderChestBlock || b instanceof ShulkerBoxBlock
                || b instanceof BarrelBlock || level.getBlockEntity(pos) instanceof Container) {
            return CONTAINER;
        }
        return null;
    }

    /** {@code kind} de uma entidade: {@link #NPC} para mobs e jogadores, {@link #OTHER} para o resto. */
    public static String kindOf(Entity e) {
        return e instanceof Mob || e instanceof Player ? NPC : OTHER;
    }

    /**
     * Só abre com redstone (porta e alçapão de ferro): {@code reason = "locked"}.
     * TODO(fase-8, minecraft): contêiner trancado (LockCode) também deveria dar "locked".
     */
    public static boolean isLocked(BlockState state) {
        if (state.getBlock() instanceof DoorBlock door) {
            return !door.type().canOpenByHand();
        }
        return state.is(Blocks.IRON_TRAPDOOR);
    }

    /**
     * {@code state} depois de usar: {@code open}/{@code closed} (porta, alçapão, portão, barril), {@code on}/{@code off}
     * (alavanca, botão) ou "" quando não faz sentido.
     */
    public static String stateOf(BlockState state) {
        Block b = state.getBlock();
        if ((b instanceof LeverBlock || b instanceof ButtonBlock) && state.hasProperty(BlockStateProperties.POWERED)) {
            return state.getValue(BlockStateProperties.POWERED) ? "on" : "off";
        }
        if (state.hasProperty(BlockStateProperties.OPEN)) {
            return state.getValue(BlockStateProperties.OPEN) ? "open" : "closed";
        }
        return "";
    }
}
