package com.evmach.modbridge.features.client.autopilot;

import java.util.IdentityHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;

import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.tags.BlockTags;
import net.minecraft.tags.TagKey;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.state.BlockState;

/**
 * Última barreira do {@code mine_block} no cliente: blocos de construção ÓBVIOS (portas, vidro, tábuas, camas, baús...)
 * são recusados com {@code reason = "protected"}. A consciência de verdade (blocos colocados por jogadores, vizinhança
 * de construção, zonas protegidas) é do servidor ({@code scan}) e do host, que só pede blocos liberados; isto só
 * impede o pior se um pedido errado chegar. Exceção: o que o próprio piloto colocou nesta sessão
 * ({@link Autopilot#placedByPilot}).
 */
final class BuildingBlocks {
    private static final List<TagKey<Block>> TAGS = List.of(
            BlockTags.PLANKS, BlockTags.DOORS, BlockTags.TRAPDOORS, BlockTags.FENCES, BlockTags.FENCE_GATES,
            BlockTags.WALLS, BlockTags.STAIRS, BlockTags.SLABS, BlockTags.BEDS, BlockTags.WOOL, BlockTags.WOOL_CARPETS,
            BlockTags.CONCRETE, BlockTags.CONCRETE_POWDERS, BlockTags.GLAZED_TERRACOTTA, BlockTags.IMPERMEABLE,
            BlockTags.STONE_BRICKS, BlockTags.ALL_SIGNS, BlockTags.BANNERS, BlockTags.RAILS, BlockTags.BUTTONS,
            BlockTags.PRESSURE_PLATES, BlockTags.CANDLES, BlockTags.FLOWER_POTS, BlockTags.SHULKER_BOXES,
            BlockTags.CAMPFIRES);

    /** Blocos de construção sem tag própria (ids sem namespace). */
    private static final Set<String> IDS = Set.of(
            "crafting_table", "furnace", "blast_furnace", "smoker", "chest", "trapped_chest", "barrel", "ender_chest",
            "bookshelf", "chiseled_bookshelf", "lectern", "anvil", "chipped_anvil", "damaged_anvil", "bell",
            "brewing_stand", "enchanting_table", "jukebox", "note_block", "beacon", "hopper", "dropper", "dispenser",
            "observer", "piston", "sticky_piston", "lever", "repeater", "comparator", "redstone_wire", "torch",
            "wall_torch", "soul_torch", "soul_wall_torch", "redstone_torch", "redstone_wall_torch", "lantern",
            "soul_lantern", "ladder", "scaffolding", "glass_pane", "iron_bars", "hay_block", "tnt", "cake",
            "iron_block", "gold_block", "diamond_block", "emerald_block", "netherite_block", "lapis_block",
            "redstone_block", "coal_block", "quartz_block", "composter", "loom", "smithing_table", "stonecutter",
            "grindstone", "cartography_table", "fletching_table", "respawn_anchor", "lodestone", "decorated_pot");

    /**
     * Pedaços de nome que só aparecem em blocos feitos pelo jogador (portas, camas, placas, cercas, escadas e lajes já
     * vêm pelas tags; "_carpet"/"_wall" ficam de fora porque o tapete de musgo e os leques de coral são naturais).
     */
    private static final String[] PARTS = {
            "glass", "brick", "_planks", "polished_", "chiseled_", "concrete", "glazed_terracotta", "stripped_",
            "lamp", "copper_grate", "copper_bulb"};

    /** Naturais apesar do nome (o mundo gera soltos). */
    private static final Set<String> NATURAL = Set.of("smooth_basalt");

    private static final Map<Block, Boolean> CACHE = new IdentityHashMap<>();

    private BuildingBlocks() {
    }

    /** true = bloco de construção óbvio (o piloto não quebra). */
    static boolean isObvious(BlockState state) {
        if (state.isAir()) {
            return false;
        }
        Block block = state.getBlock();
        Boolean cached = CACHE.get(block);
        if (cached == null) {
            cached = compute(state);
            CACHE.put(block, cached);
        }
        return cached;
    }

    private static boolean compute(BlockState state) {
        String path = BuiltInRegistries.BLOCK.getKey(state.getBlock()).getPath();
        if (NATURAL.contains(path)) {
            return false;
        }
        for (TagKey<Block> tag : TAGS) {
            if (state.is(tag)) {
                return true;
            }
        }
        if (IDS.contains(path)) {
            return true;
        }
        for (String part : PARTS) {
            if (path.contains(part)) {
                return true;
            }
        }
        return false;
    }

    /** Limpa o cache (saída do mundo: /reload e datapacks podem mudar as tags). */
    static void clearCache() {
        CACHE.clear();
    }
}
