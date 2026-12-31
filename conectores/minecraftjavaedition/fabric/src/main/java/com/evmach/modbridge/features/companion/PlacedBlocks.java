package com.evmach.modbridge.features.companion;

import com.mojang.serialization.Codec;
import it.unimi.dsi.fastutil.longs.Long2IntOpenHashMap;
import it.unimi.dsi.fastutil.longs.Long2ObjectMap;
import it.unimi.dsi.fastutil.longs.Long2ObjectOpenHashMap;
import it.unimi.dsi.fastutil.longs.LongArrayList;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.IdentityHashMap;
import java.util.List;
import java.util.Map;
import java.util.WeakHashMap;
import java.util.stream.LongStream;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.resources.Identifier;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.util.datafix.DataFixTypes;
import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.saveddata.SavedData;
import net.minecraft.world.level.saveddata.SavedDataType;

/**
 * Registro dos blocos colocados por jogadores, por dimensão (salvo com o mundo em
 * {@code <dimensão>/data/modbridge/player_placed_blocks.dat}): o parceiro NUNCA quebra um bloco daqui.
 *
 * <p><b>Anotar</b>: quando um {@link net.minecraft.server.level.ServerPlayer} coloca um bloco com um item
 * ({@code BlockItem.place}), o mixin registra toda posição que o {@code Level.setBlock} trocou de bloco durante a
 * colocação: o bloco, a outra metade de portas, camas e plantas altas, o andaime no lugar certo. Vizinhos que só
 * mudaram de forma (cerca que se liga, grama que ficou com neve) não entram, porque o bloco é o mesmo. O que o
 * parceiro coloca (torre, mesa, tocha) usa um contexto sem jogador e não entra, e a colocação dele ainda apaga uma
 * anotação velha na posição ({@link #forget}).
 *
 * <p><b>Desmarcar</b>: quando o jogador quebra ({@code ServerPlayerGameMode.destroyBlock}) ou algo destrói
 * ({@code Level.destroyBlock}) o bloco, e na consulta (limpeza preguiçosa): posição vazia (ar, fluido, fogo, planta
 * substituível) sai do registro. Outro bloco sólido no lugar (cobre que oxidou, terra que virou grama, tronco
 * descascado) continua sendo do jogador: a anotação passa a ser o bloco novo.
 *
 * <p><b>Custo</b>: consulta O(1) (hash por posição), gravação de uma entrada por bloco colocado; salva agrupado por
 * bloco ({@code "minecraft:oak_planks" -> [posições]}, posições em {@code BlockPos.asLong}).
 */
public final class PlacedBlocks extends SavedData {
    private static final Codec<PlacedBlocks> CODEC = Codec.unboundedMap(Codec.STRING, Codec.LONG_STREAM)
            .fieldOf("blocks").codec()
            .xmap(PlacedBlocks::fromSaved, PlacedBlocks::toSaved);

    /** O DataFixTypes não pode ser nulo no 26.x ({@code SavedDataStorage.readTagFromDisk} sempre chama update). */
    static final SavedDataType<PlacedBlocks> TYPE = new SavedDataType<>(
            Identifier.fromNamespaceAndPath("modbridge", "player_placed_blocks"), () -> new PlacedBlocks(), CODEC,
            DataFixTypes.SAVED_DATA_COMMAND_STORAGE);

    /** Máximo de posições anotadas numa colocação (porta = 3 setBlock, cama = 2; folga para itens de mods). */
    private static final int MAX_CAPTURED = 64;

    /**
     * O registro de cada nível, sem passar pelo {@code computeIfAbsent} (hash do record SavedDataType) a cada consulta.
     * Fraco: o mundo fechado sai sozinho; o mesmo objeto é o que o SavedDataStorage salva.
     */
    private static final Map<ServerLevel, PlacedBlocks> BY_LEVEL = new WeakHashMap<>();

    /** posição ({@code BlockPos.asLong}) → bloco que o jogador pôs ali. */
    private final Long2ObjectOpenHashMap<Block> blocks = new Long2ObjectOpenHashMap<>();
    /** chunk ({@code ChunkPos.pack}) → quantas anotações tem (para "este chunk tem algo do jogador?" em O(1)). */
    private final Long2IntOpenHashMap perChunk = new Long2IntOpenHashMap();

    // Colocação em andamento (thread do servidor): o que o Level.setBlock trocou durante o BlockItem.place.
    private static ServerLevel capturing;
    private static int captureDepth;
    private static long captureTick;
    private static final LongArrayList CAPTURED_POS = new LongArrayList();
    private static final List<Block> CAPTURED_BEFORE = new ArrayList<>();

    public PlacedBlocks() {
    }

    // ================================================================== consulta

    /** O registro da dimensão (criado vazio na primeira vez). */
    static PlacedBlocks get(ServerLevel level) {
        PlacedBlocks data = BY_LEVEL.get(level);
        if (data == null) {
            data = level.getDataStorage().computeIfAbsent(TYPE);
            BY_LEVEL.put(level, data);
        }
        return data;
    }

    /** O bloco em {@code pos} foi colocado por um jogador (e ainda está lá). O(1). */
    public static boolean isPlayerPlaced(ServerLevel level, BlockPos pos) {
        PlacedBlocks data = get(level);
        if (data.blocks.isEmpty()) {
            return false;
        }
        long key = pos.asLong();
        if (!data.blocks.containsKey(key)) {
            return false;
        }
        if (!level.isLoaded(pos)) {
            return true; // não lê chunk descarregado: na dúvida, continua do jogador
        }
        return data.validate(key, level.getBlockState(pos));
    }

    /** Este chunk tem alguma anotação (sem validar)? */
    boolean anyInChunk(int chunkX, int chunkZ) {
        return !this.perChunk.isEmpty() && this.perChunk.containsKey(ChunkPos.pack(chunkX, chunkZ));
    }

    /** Há alguma anotação nesta dimensão? */
    boolean isEmpty() {
        return this.blocks.isEmpty();
    }

    /**
     * Confere a anotação de {@code key} com o estado atual ({@code now}): mesmo bloco → do jogador; posição vazia →
     * sai do registro; outro bloco sólido → continua do jogador (anotação atualizada).
     */
    boolean validate(long key, BlockState now) {
        Block marked = this.blocks.get(key);
        if (marked == null) {
            return false;
        }
        if (now.getBlock() == marked) {
            return true;
        }
        if (now.isAir() || now.canBeReplaced()) {
            this.drop(key);
            this.setDirty();
            return false;
        }
        this.blocks.put(key, now.getBlock());
        this.setDirty();
        return true;
    }

    /** Quantos blocos anotados há na dimensão. */
    public static int size(ServerLevel level) {
        return get(level).blocks.size();
    }

    // ================================================================== gravação

    /** Anota {@code pos} como colocada por um jogador, com o bloco que está lá. */
    public static void markPlaced(ServerLevel level, BlockPos pos, Block block) {
        PlacedBlocks data = get(level);
        data.put(pos.asLong(), block);
        data.setDirty();
    }

    /** Esquece {@code pos} (o parceiro colocou um bloco ali: não é do jogador). */
    public static void forget(ServerLevel level, BlockPos pos) {
        PlacedBlocks data = get(level);
        if (!data.blocks.isEmpty() && data.drop(pos.asLong())) {
            data.setDirty();
        }
    }

    /**
     * O bloco em {@code pos} saiu (quebrado pelo jogador ou destruído): esquece {@code pos} e as vizinhas anotadas que
     * ficaram vazias junto (a outra metade da porta, da cama, da planta alta).
     */
    public static void onRemoved(ServerLevel level, BlockPos pos) {
        PlacedBlocks data = get(level);
        if (data.blocks.isEmpty()) {
            return;
        }
        boolean changed = data.drop(pos.asLong());
        for (Direction d : Direction.values()) {
            BlockPos n = pos.relative(d);
            long k = n.asLong();
            if (data.blocks.containsKey(k) && level.isLoaded(n)) {
                BlockState s = level.getBlockState(n);
                if (s.isAir() || s.canBeReplaced()) {
                    changed |= data.drop(k);
                }
            }
        }
        if (changed) {
            data.setDirty();
        }
    }

    private void put(long key, Block block) {
        if (this.blocks.put(key, block) == null) {
            this.perChunk.addTo(chunkKey(key), 1);
        }
    }

    private boolean drop(long key) {
        if (this.blocks.remove(key) == null) {
            return false;
        }
        long ck = chunkKey(key);
        if (this.perChunk.addTo(ck, -1) <= 1) {
            this.perChunk.remove(ck);
        }
        return true;
    }

    private static long chunkKey(long pos) {
        return ChunkPos.pack(BlockPos.getX(pos) >> 4, BlockPos.getZ(pos) >> 4);
    }

    // ================================================================== colocação pelo jogador (mixins)

    /** Início de um {@code BlockItem.place} de um jogador no servidor. */
    public static void beginPlayerPlace(ServerLevel level) {
        long tick = level.getGameTime();
        if (capturing != level || captureTick != tick) {
            // Colocação nova (ou sobra de uma que terminou com exceção em outro tick): recomeça.
            capturing = level;
            captureDepth = 0;
            captureTick = tick;
            CAPTURED_POS.clear();
            CAPTURED_BEFORE.clear();
        }
        captureDepth++;
    }

    /** Um {@code BlockItem.place} de jogador está em andamento neste nível (comparação de referência: barato). */
    public static boolean isCapturing(Object level) {
        return capturing != null && capturing == level;
    }

    /** Antes de um {@code Level.setBlock} durante a colocação: lembra a posição e o bloco que havia nela. */
    public static void captureBefore(Level level, BlockPos pos) {
        if (CAPTURED_POS.size() >= MAX_CAPTURED) {
            return;
        }
        CAPTURED_POS.add(pos.asLong());
        CAPTURED_BEFORE.add(level.getBlockState(pos).getBlock());
    }

    /**
     * Fim do {@code BlockItem.place}: se colocou ({@code placed}), anota as posições que trocaram de bloco e não
     * ficaram vazias.
     */
    public static void endPlayerPlace(ServerLevel level, boolean placed) {
        if (capturing != level) {
            return;
        }
        if (--captureDepth > 0) {
            return;
        }
        capturing = null;
        captureDepth = 0;
        try {
            if (!placed || CAPTURED_POS.isEmpty()) {
                return;
            }
            PlacedBlocks data = get(level);
            Map<Long, Boolean> seen = new HashMap<>();
            boolean changed = false;
            for (int i = 0; i < CAPTURED_POS.size(); i++) {
                long key = CAPTURED_POS.getLong(i);
                if (seen.putIfAbsent(key, Boolean.TRUE) != null) {
                    continue;
                }
                BlockState now = level.getBlockState(BlockPos.of(key));
                // O bloco de antes da PRIMEIRA troca nesta posição (a porta limpa o alto antes de pôr a outra metade).
                Block before = CAPTURED_BEFORE.get(i);
                if (now.isAir() || now.getBlock() == before || (!now.getFluidState().isEmpty() && now.canBeReplaced())) {
                    continue; // vizinho que só mudou de forma, posição que ficou vazia, fluido
                }
                data.put(key, now.getBlock());
                changed = true;
            }
            if (changed) {
                data.setDirty();
            }
        } finally {
            CAPTURED_POS.clear();
            CAPTURED_BEFORE.clear();
        }
    }

    // ================================================================== disco

    private static PlacedBlocks fromSaved(Map<String, LongStream> saved) {
        PlacedBlocks out = new PlacedBlocks();
        for (Map.Entry<String, LongStream> e : saved.entrySet()) {
            Identifier id = Identifier.tryParse(e.getKey());
            if (id == null || !BuiltInRegistries.BLOCK.containsKey(id)) {
                continue; // bloco que não existe mais (mod removido): esquece
            }
            Block block = BuiltInRegistries.BLOCK.getValue(id);
            e.getValue().forEach(pos -> out.put(pos, block));
        }
        return out;
    }

    private Map<String, LongStream> toSaved() {
        Map<Block, LongArrayList> byBlock = new IdentityHashMap<>();
        for (Long2ObjectMap.Entry<Block> e : this.blocks.long2ObjectEntrySet()) {
            byBlock.computeIfAbsent(e.getValue(), b -> new LongArrayList()).add(e.getLongKey());
        }
        Map<String, LongStream> out = new HashMap<>();
        for (Map.Entry<Block, LongArrayList> e : byBlock.entrySet()) {
            out.put(BuiltInRegistries.BLOCK.getKey(e.getKey()).toString(), Arrays.stream(e.getValue().toLongArray()));
        }
        return out;
    }
}
