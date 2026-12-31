package com.evmach.modbridge.features.companion;

import it.unimi.dsi.fastutil.longs.Long2ByteOpenHashMap;
import it.unimi.dsi.fastutil.longs.Long2ObjectOpenHashMap;
import java.util.IdentityHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.function.Supplier;
import net.minecraft.core.BlockPos;
import net.minecraft.core.SectionPos;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.core.registries.Registries;
import net.minecraft.resources.Identifier;
import net.minecraft.resources.ResourceKey;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.tags.TagKey;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.chunk.LevelChunk;
import net.minecraft.world.level.chunk.LevelChunkSection;

/**
 * A regra única do que o parceiro pode quebrar ({@link #canBreak}). O parceiro quebra o que existe naturalmente no
 * mundo para chegar ao que quer, e não a construção de um jogador, inclusive as feitas antes do mod existir — só quando
 * o host diz que não há outro caminho ({@link #mayOpen}). As
 * camadas, nesta ordem (a primeira que barra dá o motivo):
 * <ol>
 *   <li>{@link PlacedBlocks}: bloco colocado por um jogador → NUNCA.</li>
 *   <li>Bloco "de construção" ({@link #isBuildingBlock}): o que não existe solto na natureza (tábuas, escadas, lajes,
 *       portas, vidro, tijolos, lã, concreto, terracota tingida, camas, baús, fornalhas, tochas, placas, trilhos,
 *       blocos de minério compactados...) → NUNCA, nem como alvo nem como obstáculo; vale também nas construções
 *       geradas (vilas, minas): melhor ser conservador. Exceção: o que o próprio parceiro colocou nesta tarefa (torre,
 *       mesa de trabalho, tocha).</li>
 *   <li>Zona protegida: a até {@link #BED_RADIUS} blocos da cama/ponto de renascimento do dono e as
 *       {@link ProtectedZones} do host.</li>
 *   <li>Bloco natural perto de construção: tronco, pedra, terra... a até {@link #NEAR} blocos (cubo 5×5×5) de um
 *       bloco de construção ou do jogador faz parte da construção (parede de troncos da casa, piso de pedra ao lado do
 *       vidro).</li>
 * </ol>
 * A vizinhança (4) é a única parte cara: só olha as seções 16³ cuja paleta pode ter bloco de construção e os chunks
 * com anotação do jogador, sai no primeiro achado e guarda o resultado por posição (cache da tarefa, renovado a cada
 * 30 s). As camadas 1–3 são O(1) ({@link #cheapCheck}), para varreduras grandes.
 */
final class CompanionBreakRules {
    /** Por que não pode quebrar (vai no fim da ação como {@code protection}). */
    enum Verdict {
        OK(""),
        PLAYER_PLACED("player_placed"),
        BUILDING("building"),
        PROTECTED_ZONE("protected_zone"),
        NEAR_BUILDING("near_building");

        final String id;

        Verdict(String id) {
            this.id = id;
        }

        boolean ok() {
            return this == OK;
        }
    }

    /** Distância (em cada eixo) até um bloco de construção que torna o bloco natural parte da construção. */
    static final int NEAR = 2;
    /** Raio protegido em volta da cama/ponto de renascimento do dono. */
    static final int BED_RADIUS = 12;
    /** Validade do cache da vizinhança (o jogador pode construir durante a tarefa). */
    private static final long CACHE_TICKS = 20L * 30;
    private static final int MAX_CACHE = 65_536;
    private static final int MAX_OWN = 512;

    private static final byte NEAR_YES = 1;
    private static final byte NEAR_NO = 2;

    /** Tags do jogo com blocos que não existem soltos na natureza. Tag que não existir só não casa com nada. */
    private static final List<TagKey<Block>> BUILDING_TAGS = List.of(
            tag("planks"), tag("wooden_stairs"), tag("stairs"), tag("slabs"), tag("wooden_slabs"), tag("walls"),
            tag("fences"), tag("wooden_fences"), tag("fence_gates"), tag("doors"), tag("trapdoors"),
            tag("beds"), tag("wool"), tag("wool_carpets"), tag("wool_stairs"), tag("wool_slabs"),
            tag("concrete"), tag("concrete_powders"), tag("concrete_stairs"), tag("concrete_slabs"),
            tag("glazed_terracotta"), tag("impermeable"), tag("stone_bricks"),
            tag("all_signs"), tag("banners"), tag("candles"), tag("candle_cakes"), tag("flower_pots"), tag("rails"),
            tag("buttons"), tag("pressure_plates"), tag("anvil"), tag("shulker_boxes"), tag("copper_chests"),
            tag("copper_golem_statues"), tag("lightning_rods"), tag("wooden_shelves"), tag("cauldrons"),
            tag("campfires"), tag("lanterns"), tag("bars"), tag("chains"), tag("skulls"),
            tag("beacon_base_blocks"), tag("copper"), tag("enchantment_power_provider"));
    private static final TagKey<Block> BEDS = tag("beds");
    private static final TagKey<Block> DOORS = tag("doors");
    private static final TagKey<Block> TERRACOTTA = tag("terracotta");
    /** Terracota que o planalto (badlands) gera solta: natural. */
    private static final TagKey<Block> BADLANDS_TERRACOTTA = tag("badlands_terracotta");

    /** Blocos de construção sem tag própria (ids sem namespace: vale também para blocos de mods com o mesmo nome). */
    private static final Set<String> BUILDING_IDS = Set.of(
            "crafting_table", "furnace", "blast_furnace", "smoker", "chest", "trapped_chest", "barrel", "ender_chest",
            "bell", "lectern", "composter", "cartography_table", "fletching_table", "smithing_table", "stonecutter",
            "grindstone", "loom", "brewing_stand", "enchanting_table", "bookshelf", "chiseled_bookshelf", "jukebox",
            "note_block", "beacon", "hopper", "dropper", "dispenser", "observer", "piston", "sticky_piston",
            "piston_head", "lever", "repeater", "comparator", "redstone_wire", "daylight_detector", "target",
            "tripwire_hook", "tripwire", "ladder", "scaffolding", "end_rod", "beehive", "decorated_pot", "crafter",
            "lodestone", "respawn_anchor", "conduit", "cake", "hay_block", "coal_block", "redstone_block",
            "lapis_block", "quartz_block", "quartz_pillar", "quartz_bricks", "slime_block", "honey_block",
            "honeycomb_block", "dried_kelp_block", "packed_mud", "resin_block", "tnt", "carved_pumpkin",
            "iron_block", "gold_block", "diamond_block", "emerald_block", "netherite_block", "copper_block");

    /** Pedaços de nome que só aparecem em blocos feitos pelo jogador (tijolos, polidos, vidro, concreto...). */
    private static final String[] BUILDING_PARTS = {
            "brick", "_tiles", "polished_", "chiseled_", "cut_", "smooth_", "glass", "concrete", "glazed_terracotta",
            "lantern", "lamp", "purpur", "prismarine", "stripped_", "copper_bulb", "copper_grate"};

    /** Naturais apesar do nome (o mundo gera soltos). */
    private static final Set<String> NATURAL_IDS = Set.of(
            "smooth_basalt", "raw_iron_block", "raw_copper_block", "raw_gold_block", "bee_nest", "moss_carpet",
            "pale_moss_carpet", "torchflower", "torchflower_crop");

    /** Bloco → é de construção (calculado uma vez por bloco; limpo a cada tarefa, por causa de /reload). */
    private static final Map<Block, Boolean> BUILDING_CACHE = new IdentityHashMap<>();

    /** Dono cuja cama/ponto de renascimento é zona protegida (o dono do parceiro; no piloto automático, o jogador). */
    private final Supplier<Entity> owner;
    /** O que ele colocou nesta tarefa: posição → bloco (torre, mesa, tocha). Pode quebrar e não conta como construção. */
    private final Long2ObjectOpenHashMap<Block> own = new Long2ObjectOpenHashMap<>();
    /** Posição → perto de construção (cache da tarefa). */
    private final Long2ByteOpenHashMap near = new Long2ByteOpenHashMap();
    /** Seção 16³ ({@code SectionPos.asLong}) → a paleta pode ter bloco de construção (cache da tarefa). */
    private final Long2ByteOpenHashMap sections = new Long2ByteOpenHashMap();
    private ServerLevel cacheLevel;
    private long cacheStart = Long.MIN_VALUE;

    // Cama/ponto de renascimento do dono (relido uma vez por tick).
    private long bedTick = Long.MIN_VALUE;
    private ResourceKey<Level> bedDimension;
    private BlockPos bedPos;

    CompanionBreakRules(CompanionEntity mob) {
        this(mob::getOwner);
    }

    /** Regras com outro "dono" (protocolo 1.7: o piloto automático usa as do próprio jogador). */
    CompanionBreakRules(Supplier<Entity> owner) {
        this.owner = owner;
    }

    private static TagKey<Block> tag(String path) {
        return TagKey.create(Registries.BLOCK, Identifier.withDefaultNamespace(path));
    }

    // ================================================================== tarefa

    /** Nova tarefa: esquece o que ele colocou na anterior e os caches. */
    void newTask() {
        this.own.clear();
        this.near.clear();
        this.sections.clear();
        this.cacheLevel = null;
        BUILDING_CACHE.clear();
    }

    /** Ele colocou {@code block} em {@code pos} nesta tarefa: pode tirar de volta e não protege os vizinhos. */
    void markOwn(BlockPos pos, Block block) {
        if (this.own.size() >= MAX_OWN) {
            this.own.clear();
        }
        this.own.put(pos.asLong(), block);
        this.near.clear(); // a vizinhança dependia do bloco que estava ali
    }

    private boolean isOwn(long key, BlockState state) {
        if (this.own.isEmpty()) {
            return false;
        }
        Block b = this.own.get(key);
        if (b == null) {
            return false;
        }
        if (b != state.getBlock()) {
            this.own.remove(key); // trocaram o bloco: não é mais dele
            return false;
        }
        return true;
    }

    // ================================================================== a regra

    /** Pode quebrar o bloco em {@code pos}. */
    boolean canBreak(ServerLevel level, BlockPos pos) {
        return this.check(level, pos).ok();
    }

    Verdict check(ServerLevel level, BlockPos pos) {
        return this.check(level, pos, level.getBlockState(pos));
    }

    /** Todas as camadas. */
    Verdict check(ServerLevel level, BlockPos pos, BlockState state) {
        Verdict v = this.cheapCheck(level, pos, state);
        if (v != Verdict.OK || state.isAir() || this.isOwn(pos.asLong(), state)) {
            return v;
        }
        return this.nearBuilding(level, pos) ? Verdict.NEAR_BUILDING : Verdict.OK;
    }

    /** Só as camadas O(1): do jogador, de construção, zona protegida (para varreduras grandes). */
    Verdict cheapCheck(ServerLevel level, BlockPos pos, BlockState state) {
        if (state.isAir()) {
            return Verdict.OK;
        }
        if (PlacedBlocks.isPlayerPlaced(level, pos)) {
            return Verdict.PLAYER_PLACED;
        }
        if (this.isOwn(pos.asLong(), state)) {
            return Verdict.OK;
        }
        if (isBuildingBlock(state)) {
            return Verdict.BUILDING;
        }
        if (this.inZone(level, pos)) {
            return Verdict.PROTECTED_ZONE;
        }
        return Verdict.OK;
    }

    /**
     * O que barra é só "é construção" (do jogador, bloco de construção ou colado numa)? Então ele pode abrir passagem quando
     * o host pede ({@code break_block.allow_building}: não achou outro caminho). Zona protegida, cama e porta, nunca.
     */
    boolean mayOpen(ServerLevel level, BlockPos pos, BlockState state) {
        return !this.inZone(level, pos) && !state.is(BEDS) && !state.is(DOORS);
    }

    // ================================================================== bloco de construção

    /** O bloco não existe solto na natureza (tags do jogo + lista + nome). Calculado uma vez por bloco. */
    static boolean isBuildingBlock(BlockState state) {
        Block block = state.getBlock();
        Boolean cached = BUILDING_CACHE.get(block);
        if (cached == null) {
            cached = computeBuilding(state);
            BUILDING_CACHE.put(block, cached);
        }
        return cached;
    }

    private static boolean computeBuilding(BlockState state) {
        if (state.isAir()) {
            return false;
        }
        String path = BuiltInRegistries.BLOCK.getKey(state.getBlock()).getPath();
        if (NATURAL_IDS.contains(path)) {
            return false;
        }
        for (TagKey<Block> t : BUILDING_TAGS) {
            if (state.is(t)) {
                return true;
            }
        }
        if (state.is(TERRACOTTA) && !state.is(BADLANDS_TERRACOTTA)) {
            return true; // terracota tingida (a do planalto é natural)
        }
        if (BUILDING_IDS.contains(path)) {
            return true;
        }
        for (String part : BUILDING_PARTS) {
            if (path.contains(part)) {
                return true;
            }
        }
        // Tochas (não "torchflower"), madeira com casca nos 6 lados.
        return path.equals("torch") || path.endsWith("_torch") || path.endsWith("_wood") || path.endsWith("_hyphae");
    }

    // ================================================================== zonas

    private boolean inZone(ServerLevel level, BlockPos pos) {
        this.refreshBed(level);
        if (this.bedPos != null && level.dimension().equals(this.bedDimension)
                && this.bedPos.distSqr(pos) <= (double) BED_RADIUS * BED_RADIUS) {
            return true;
        }
        return ProtectedZones.at(level, pos) != null;
    }

    /** A cama/âncora/ponto de renascimento pessoal do dono (sem um, não há zona do dono). */
    private void refreshBed(ServerLevel level) {
        long t = level.getGameTime();
        if (t == this.bedTick) {
            return;
        }
        this.bedTick = t;
        this.bedPos = null;
        this.bedDimension = null;
        Entity owner = this.owner.get();
        if (owner instanceof ServerPlayer player) {
            ServerPlayer.RespawnConfig rc = player.getRespawnConfig();
            if (rc != null && rc.respawnData() != null) {
                this.bedPos = rc.respawnData().pos();
                this.bedDimension = rc.respawnData().dimension();
            }
        }
    }

    // ================================================================== vizinhança

    private void refreshCache(ServerLevel level) {
        long t = level.getGameTime();
        if (level != this.cacheLevel || t - this.cacheStart > CACHE_TICKS || t < this.cacheStart
                || this.near.size() > MAX_CACHE) {
            this.cacheLevel = level;
            this.cacheStart = t;
            this.near.clear();
            this.sections.clear();
        }
    }

    /** Há bloco de construção ou do jogador a até {@link #NEAR} blocos (cubo 5×5×5), fora os que ele colocou. */
    private boolean nearBuilding(ServerLevel level, BlockPos pos) {
        this.refreshCache(level);
        long key = pos.asLong();
        byte cached = this.near.get(key);
        if (cached != 0) {
            return cached == NEAR_YES;
        }
        boolean result = this.scanNear(level, pos);
        this.near.put(key, result ? NEAR_YES : NEAR_NO);
        return result;
    }

    private boolean scanNear(ServerLevel level, BlockPos pos) {
        PlacedBlocks placed = PlacedBlocks.get(level);
        boolean anyPlaced = !placed.isEmpty();
        int px = pos.getX();
        int py = pos.getY();
        int pz = pos.getZ();
        int x0 = px - NEAR;
        int x1 = px + NEAR;
        int z0 = pz - NEAR;
        int z1 = pz + NEAR;
        int y0 = Math.max(py - NEAR, level.getMinY());
        int y1 = Math.min(py + NEAR, level.getMinY() + level.getHeight() - 1);
        for (int cx = x0 >> 4; cx <= x1 >> 4; cx++) {
            for (int cz = z0 >> 4; cz <= z1 >> 4; cz++) {
                LevelChunk chunk = level.getChunkSource().getChunkNow(cx, cz);
                if (chunk == null) {
                    continue; // não carregado: não lê (nem carrega)
                }
                boolean placedHere = anyPlaced && placed.anyInChunk(cx, cz);
                int ax = Math.max(x0, cx << 4);
                int bx = Math.min(x1, (cx << 4) + 15);
                int az = Math.max(z0, cz << 4);
                int bz = Math.min(z1, (cz << 4) + 15);
                int y = y0;
                while (y <= y1) {
                    int sy = SectionPos.blockToSectionCoord(y);
                    int sectionEnd = Math.min(y1, (sy << 4) + 15);
                    LevelChunkSection section = chunk.getSection(chunk.getSectionIndex(y));
                    boolean buildingHere = !section.hasOnlyAir() && this.sectionMayHaveBuilding(section, cx, sy, cz);
                    if (buildingHere || placedHere) {
                        for (int yy = y; yy <= sectionEnd; yy++) {
                            for (int xx = ax; xx <= bx; xx++) {
                                for (int zz = az; zz <= bz; zz++) {
                                    if (xx == px && yy == py && zz == pz) {
                                        continue;
                                    }
                                    BlockState s = section.getBlockState(xx & 15, yy & 15, zz & 15);
                                    if (s.isAir()) {
                                        continue;
                                    }
                                    long k = BlockPos.asLong(xx, yy, zz);
                                    if (placedHere && placed.validate(k, s)) {
                                        return true;
                                    }
                                    if (buildingHere && isBuildingBlock(s) && !this.isOwn(k, s)) {
                                        return true;
                                    }
                                }
                            }
                        }
                    }
                    y = sectionEnd + 1;
                }
            }
        }
        return false;
    }

    /** A paleta da seção pode ter bloco de construção? (guardado por seção nesta tarefa) */
    private boolean sectionMayHaveBuilding(LevelChunkSection section, int sx, int sy, int sz) {
        long key = SectionPos.asLong(sx, sy, sz);
        byte cached = this.sections.get(key);
        if (cached != 0) {
            return cached == NEAR_YES;
        }
        boolean may = section.maybeHas(CompanionBreakRules::isBuildingBlock);
        this.sections.put(key, may ? NEAR_YES : NEAR_NO);
        return may;
    }
}
