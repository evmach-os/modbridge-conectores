package com.evmach.modbridge.server;

import java.util.ArrayList;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;

import com.evmach.modbridge.core.Capabilities;
import com.evmach.modbridge.core.Log;
import com.evmach.modbridge.protocol.v1.BlockInfo;
import com.evmach.modbridge.protocol.v1.BlocksResponse;
import com.evmach.modbridge.protocol.v1.Vec3;

import net.minecraft.core.BlockPos;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.tags.BlockTags;
import net.minecraft.tags.FluidTags;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.FallingBlock;
import net.minecraft.world.level.block.LiquidBlock;
import net.minecraft.world.level.block.entity.BlockEntity;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.chunk.LevelChunk;

/**
 * Leitura de blocos de uma região (protocolo 1.8, {@code World.GetBlocks}, capacidade {@code world.blocks}): só
 * traduz o que o jogo diz — paleta de ids, índice por célula e, opcionalmente, as propriedades de cada tipo
 * ({@link BlockInfo}). Nenhuma decisão mora aqui: procurar, planejar caminho e escolher o que quebrar é do host.
 *
 * <p>Roda na thread do servidor. Região inclusiva, cada eixo arredondado para baixo, min/max podem vir trocados; no
 * máximo {@value Capabilities#WORLD_BLOCKS_MAX_CELLS} células. Chunk não carregado ou fora da altura do mundo → a
 * entrada "" da paleta (desconhecido). Todo bloco de ar (ar, ar de caverna, ar do vazio) é a entrada 0
 * ("minecraft:air").
 */
public final class BlockReader {
    public static final String AIR = "minecraft:air";
    public static final String UNKNOWN = "";

    /** Drop típico por bloco (dado do jogo: tabela de saque; não guarda nada do mundo). */
    private static final Map<Block, String> DROP_CACHE = new ConcurrentHashMap<>();
    /** Quantas vezes rolar a tabela de saque para escolher o drop mais comum (cascalho: cascalho, não sílex). */
    private static final int DROP_ROLLS = 5;

    /** Pedido inválido (vira INVALID_ARGUMENT). */
    public static final class InvalidRegion extends IllegalArgumentException {
        private static final long serialVersionUID = 1L;

        InvalidRegion(String message) {
            super(message);
        }
    }

    private BlockReader() {
    }

    /** Lê a região [a, b] (inclusiva) de {@code level}. */
    public static BlocksResponse read(ServerLevel level, String worldId, Vec3 a, Vec3 b, boolean includeInfo) {
        if (!finite(a) || !finite(b)) {
            throw new InvalidRegion("get_blocks: min/max com valores não finitos");
        }
        int minX = (int) Math.floor(Math.min(a.getX(), b.getX()));
        int minY = (int) Math.floor(Math.min(a.getY(), b.getY()));
        int minZ = (int) Math.floor(Math.min(a.getZ(), b.getZ()));
        int maxX = (int) Math.floor(Math.max(a.getX(), b.getX()));
        int maxY = (int) Math.floor(Math.max(a.getY(), b.getY()));
        int maxZ = (int) Math.floor(Math.max(a.getZ(), b.getZ()));
        long sx = (long) maxX - minX + 1L;
        long sy = (long) maxY - minY + 1L;
        long sz = (long) maxZ - minZ + 1L;
        long cells = sx * sy * sz;
        if (sx <= 0 || sy <= 0 || sz <= 0 || cells > Capabilities.WORLD_BLOCKS_MAX_CELLS) {
            throw new InvalidRegion("get_blocks: região de " + sx + "x" + sy + "x" + sz + " = " + cells
                    + " células; o máximo é " + Capabilities.WORLD_BLOCKS_MAX_CELLS + " (divida em pedaços)");
        }
        int nx = (int) sx;
        int ny = (int) sy;
        int nz = (int) sz;

        List<String> palette = new ArrayList<>();
        List<BlockState> paletteStates = new ArrayList<>();
        Map<Block, Integer> index = new HashMap<>();
        palette.add(AIR);
        paletteStates.add(Blocks.AIR.defaultBlockState());
        int unknown = -1;

        Map<Long, LevelChunk> chunks = new HashMap<>();
        BlocksResponse.Builder out = BlocksResponse.newBuilder()
                .setWorld(worldId)
                .setOrigin(Vec3.newBuilder().setX(minX).setY(minY).setZ(minZ))
                .setSizeX(nx)
                .setSizeY(ny)
                .setSizeZ(nz);
        BlockPos.MutableBlockPos pos = new BlockPos.MutableBlockPos();
        for (int y = 0; y < ny; y++) {
            int wy = minY + y;
            boolean outside = level.isOutsideBuildHeight(wy);
            for (int z = 0; z < nz; z++) {
                int wz = minZ + z;
                for (int x = 0; x < nx; x++) {
                    int wx = minX + x;
                    LevelChunk chunk = outside ? null : chunk(level, chunks, wx >> 4, wz >> 4);
                    int cell;
                    if (chunk == null) {
                        if (unknown < 0) {
                            unknown = palette.size();
                            palette.add(UNKNOWN);
                            paletteStates.add(null);
                        }
                        cell = unknown;
                    } else {
                        BlockState state = chunk.getBlockState(pos.set(wx, wy, wz));
                        if (state.isAir()) {
                            cell = 0;
                        } else {
                            Integer i = index.get(state.getBlock());
                            if (i == null) {
                                i = palette.size();
                                index.put(state.getBlock(), i);
                                palette.add(BuiltInRegistries.BLOCK.getKey(state.getBlock()).toString());
                                paletteStates.add(state);
                            }
                            cell = i;
                        }
                    }
                    out.addCells(cell);
                }
            }
        }
        out.addAllPalette(palette);
        if (includeInfo) {
            BlockPos probe = new BlockPos(minX, minY, minZ);
            for (int i = 0; i < palette.size(); i++) {
                out.addInfo(info(level, probe, palette.get(i), paletteStates.get(i)));
            }
        }
        return out.build();
    }

    private static LevelChunk chunk(ServerLevel level, Map<Long, LevelChunk> cache, int cx, int cz) {
        long key = ((long) cx << 32) ^ (cz & 0xFFFFFFFFL);
        if (cache.containsKey(key)) {
            return cache.get(key);
        }
        LevelChunk c = level.getChunkSource().getChunkNow(cx, cz);
        cache.put(key, c);
        return c;
    }

    private static boolean finite(Vec3 v) {
        return Double.isFinite(v.getX()) && Double.isFinite(v.getY()) && Double.isFinite(v.getZ());
    }

    // ================================================================== propriedades

    /**
     * Propriedades do tipo, a partir do estado visto na região (o primeiro). Ver {@link BlockInfo}: solid = colisão de
     * bloco cheio; passable = sem colisão e sem fluido; liquid = bloco de fluido; tool pelas tags
     * {@code mineable/*}; tier pelas tags {@code needs_*_tool}; drop = o item mais comum da tabela de saque com a
     * ferramenta certa do nível certo; tags = as do bloco.
     */
    public static BlockInfo info(ServerLevel level, BlockPos pos, String id, BlockState state) {
        BlockInfo.Builder b = BlockInfo.newBuilder().setId(id);
        if (state == null) {
            b.setHardness(-1.0); // desconhecido: nada a afirmar (não carregado / fora do mundo)
            return b.build();
        }
        Block block = state.getBlock();
        boolean fluid = !state.getFluidState().isEmpty();
        boolean liquid = fluid && block instanceof LiquidBlock;
        boolean emptyShape = state.getCollisionShape(level, pos).isEmpty();
        b.setSolid(!liquid && state.isCollisionShapeFullBlock(level, pos))
                .setPassable(emptyShape && !liquid)
                .setLiquid(liquid)
                .setDangerous(dangerous(state))
                .setFalls(block instanceof FallingBlock)
                .setReplaceable(state.canBeReplaced())
                .setHardness(state.getDestroySpeed(level, pos));
        String tool = tool(state);
        int tier = tier(state);
        b.setTool(tool).setTier(tier);
        if (!state.isAir() && !liquid) {
            b.setDrop(drop(level, pos, state, tool, tier));
        }
        state.tags().map(t -> t.location().toString()).sorted().forEach(b::addTags);
        return b.build();
    }

    private static boolean dangerous(BlockState s) {
        return s.getFluidState().is(FluidTags.LAVA) || s.is(BlockTags.FIRE) || s.is(BlockTags.CAMPFIRES)
                || s.is(Blocks.LAVA) || s.is(Blocks.CACTUS) || s.is(Blocks.MAGMA_BLOCK) || s.is(Blocks.SWEET_BERRY_BUSH)
                || s.is(Blocks.POWDER_SNOW) || s.is(Blocks.WITHER_ROSE) || s.is(Blocks.POINTED_DRIPSTONE);
    }

    /** "pickaxe" | "axe" | "shovel" | "hoe" (tags mineable/*), "shears"/"sword" (teia...), ou "" (a mão serve). */
    private static String tool(BlockState s) {
        if (s.is(BlockTags.MINEABLE_WITH_PICKAXE)) {
            return "pickaxe";
        }
        if (s.is(BlockTags.MINEABLE_WITH_AXE)) {
            return "axe";
        }
        if (s.is(BlockTags.MINEABLE_WITH_SHOVEL)) {
            return "shovel";
        }
        if (s.is(BlockTags.MINEABLE_WITH_HOE)) {
            return "hoe";
        }
        if (s.requiresCorrectToolForDrops()) {
            if (new ItemStack(Items.SHEARS).isCorrectToolForDrops(s)) {
                return "shears";
            }
            if (new ItemStack(Items.IRON_SWORD).isCorrectToolForDrops(s)) {
                return "sword";
            }
        }
        return "";
    }

    /** 0 = qualquer (ou a mão), 1 madeira/ouro, 2 pedra, 3 ferro, 4 diamante (tags needs_*_tool). */
    private static int tier(BlockState s) {
        if (s.is(BlockTags.NEEDS_DIAMOND_TOOL)) {
            return 4;
        }
        if (s.is(BlockTags.NEEDS_IRON_TOOL)) {
            return 3;
        }
        if (s.is(BlockTags.NEEDS_STONE_TOOL)) {
            return 2;
        }
        return s.requiresCorrectToolForDrops() ? 1 : 0;
    }

    /** Ferramenta de teste do tipo e do nível (madeira, pedra, ferro, diamante); vazia = a mão. */
    private static ItemStack probeTool(String tool, int tier) {
        Item item = switch (tool) {
            case "pickaxe" -> pick(tier, Items.WOODEN_PICKAXE, Items.STONE_PICKAXE, Items.IRON_PICKAXE, Items.DIAMOND_PICKAXE);
            case "axe" -> pick(tier, Items.WOODEN_AXE, Items.STONE_AXE, Items.IRON_AXE, Items.DIAMOND_AXE);
            case "shovel" -> pick(tier, Items.WOODEN_SHOVEL, Items.STONE_SHOVEL, Items.IRON_SHOVEL, Items.DIAMOND_SHOVEL);
            case "hoe" -> pick(tier, Items.WOODEN_HOE, Items.STONE_HOE, Items.IRON_HOE, Items.DIAMOND_HOE);
            case "shears" -> Items.SHEARS;
            case "sword" -> Items.IRON_SWORD;
            default -> null;
        };
        return item == null ? ItemStack.EMPTY : new ItemStack(item);
    }

    private static Item pick(int tier, Item wood, Item stone, Item iron, Item diamond) {
        return switch (Math.max(1, Math.min(4, tier))) {
            case 1 -> wood;
            case 2 -> stone;
            case 3 -> iron;
            default -> diamond;
        };
    }

    /** O item mais comum em {@value #DROP_ROLLS} rolagens da tabela de saque, com a ferramenta certa; "" se nada. */
    private static String drop(ServerLevel level, BlockPos pos, BlockState state, String tool, int tier) {
        Block block = state.getBlock();
        String cached = DROP_CACHE.get(block);
        if (cached != null) {
            return cached;
        }
        String best = "";
        try {
            ItemStack probe = probeTool(tool, tier);
            Map<String, Integer> seen = new LinkedHashMap<>();
            for (int i = 0; i < DROP_ROLLS; i++) {
                for (ItemStack s : Block.getDrops(state, level, pos, (BlockEntity) null, null, probe)) {
                    if (!s.isEmpty()) {
                        seen.merge(BuiltInRegistries.ITEM.getKey(s.getItem()).toString(), 1, Integer::sum);
                        break; // o primeiro item de cada rolagem
                    }
                }
            }
            int bestN = 0;
            for (Map.Entry<String, Integer> e : seen.entrySet()) {
                if (e.getValue() > bestN) {
                    best = e.getKey();
                    bestN = e.getValue();
                }
            }
        } catch (RuntimeException e) {
            // Tabela que exige contexto que não temos (block entity...): "varia".
            Log.debug("get_blocks: sem drop para {}: {}", BuiltInRegistries.BLOCK.getKey(block), e.toString());
            best = "";
        }
        DROP_CACHE.put(block, best);
        return best;
    }
}
