package com.evmach.modbridge.server;

import java.util.ArrayList;
import java.util.Comparator;
import java.util.List;
import java.util.Locale;
import java.util.Set;

import com.evmach.modbridge.core.Values;
import com.evmach.modbridge.protocol.v1.ObjectsResponse;
import com.evmach.modbridge.protocol.v1.Vec3;
import com.evmach.modbridge.protocol.v1.WorldObject;

import net.minecraft.core.BlockPos;
import net.minecraft.core.SectionPos;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.tags.BlockTags;
import net.minecraft.world.entity.item.ItemEntity;
import net.minecraft.world.item.ItemStack;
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
import net.minecraft.world.level.block.state.properties.BedPart;
import net.minecraft.world.level.block.state.properties.BlockStateProperties;
import net.minecraft.world.level.block.state.properties.DoubleBlockHalf;
import net.minecraft.world.level.chunk.LevelChunk;
import net.minecraft.world.level.chunk.LevelChunkSection;
import net.minecraft.world.phys.AABB;

/**
 * Objetos por perto (complemento do protocolo 1.9, {@code World.GetObjects}, capacidade {@code world.objects};
 * CONTRACTS.md §22.9): só lista, em vocabulário neutro — quem decide o que usar é o host. Blocos que se usam com o
 * clique direito num raio ({@code id} = {@code "block:x,y,z"}, aceito pelo interact/activate) e os itens no chão
 * ({@code kind = "item"}, {@code id} = UUID da entidade). Não lê chunk não carregado (nem carrega).
 *
 * <p>Kinds no Minecraft: {@code door} (porta, alçapão, portão; {@code extra.door_type}), {@code container} (baú, barril,
 * baú do ender, caixa de shulker, funil, ejetor), {@code station} ({@code extra.station}: {@code crafting_table},
 * {@code furnace}, {@code smelter} = alto-forno, {@code cooking} = defumador/fogueira, {@code anvil},
 * {@code smithing_table}, {@code grindstone}, {@code stonecutter}, {@code loom}, {@code cartography_table},
 * {@code alchemy} = suporte de poções, {@code enchanting}), {@code light} (tocha, lanterna, vela, lâmpada, abóbora de
 * lanterna), {@code lever}, {@code button}, {@code bed} e {@code item}. Não existem aqui: {@code corpse} e
 * {@code ore_vein} (minério é bloco: o host lê com {@code World.GetBlocks} e quebra com {@code break_block}).
 * Trancado = porta/alçapão de ferro ({@code locked = true}, {@code lock_level = "redstone"}).
 */
public final class WorldObjects {
    public static final double DEFAULT_RADIUS = 16.0;
    public static final double MAX_RADIUS = 64.0;
    public static final int DEFAULT_LIMIT = 64;
    public static final int MAX_LIMIT = 256;
    /** Os kinds que o Minecraft informa (params de world.objects). */
    public static final List<String> KINDS =
            List.of("door", "container", "station", "light", "lever", "button", "bed", "item");
    /** Os tipos de estação que o Minecraft informa (params de world.objects). */
    public static final List<String> STATIONS = List.of("crafting_table", "furnace", "smelter", "cooking", "anvil",
            "smithing_table", "grindstone", "stonecutter", "loom", "cartography_table", "alchemy", "enchanting");

    /** Classificação de um bloco: o kind neutro e o detalhe ({@code station} ou {@code door_type}). */
    public record Kind(String kind, String detail) {
    }

    private WorldObjects() {
    }

    /** Pode ser objeto? (Filtro barato do {@code maybeHas} das seções.) */
    static boolean mayBeObject(BlockState s) {
        return classify(s) != null;
    }

    /** Kind neutro de um bloco; null = não é objeto (ou é a metade de cima da porta / o pé da cama). */
    public static Kind classify(BlockState s) {
        if (s.isAir()) {
            return null;
        }
        Block b = s.getBlock();
        String station = stationOf(s);
        if (station != null) {
            return new Kind("station", station);
        }
        if (b instanceof DoorBlock) {
            if (s.hasProperty(BlockStateProperties.DOUBLE_BLOCK_HALF)
                    && s.getValue(BlockStateProperties.DOUBLE_BLOCK_HALF) != DoubleBlockHalf.LOWER) {
                return null; // a porta conta uma vez (metade de baixo)
            }
            return new Kind("door", Interactables.DOOR);
        }
        if (b instanceof TrapDoorBlock) {
            return new Kind("door", Interactables.TRAPDOOR);
        }
        if (b instanceof FenceGateBlock) {
            return new Kind("door", Interactables.GATE);
        }
        if (b instanceof ChestBlock || b instanceof EnderChestBlock || b instanceof ShulkerBoxBlock
                || b instanceof BarrelBlock || s.is(Blocks.HOPPER) || s.is(Blocks.DISPENSER) || s.is(Blocks.DROPPER)) {
            return new Kind("container", "");
        }
        if (b instanceof LeverBlock) {
            return new Kind("lever", "");
        }
        if (b instanceof ButtonBlock) {
            return new Kind("button", "");
        }
        if (s.is(BlockTags.BEDS)) {
            if (s.hasProperty(BlockStateProperties.BED_PART) && s.getValue(BlockStateProperties.BED_PART) != BedPart.HEAD) {
                return null; // a cama conta uma vez (cabeceira)
            }
            return new Kind("bed", "");
        }
        if (s.is(Blocks.TORCH) || s.is(Blocks.WALL_TORCH) || s.is(Blocks.SOUL_TORCH) || s.is(Blocks.SOUL_WALL_TORCH)
                || s.is(Blocks.REDSTONE_TORCH) || s.is(Blocks.REDSTONE_WALL_TORCH) || s.is(Blocks.LANTERN)
                || s.is(Blocks.SOUL_LANTERN) || s.is(Blocks.REDSTONE_LAMP) || s.is(Blocks.JACK_O_LANTERN)
                || s.is(BlockTags.CANDLES)) {
            return new Kind("light", "");
        }
        return null;
    }

    /** Tipo de estação de fabricação (vocabulário neutro); null = não é estação. */
    public static String stationOf(BlockState s) {
        if (s.is(Blocks.CRAFTING_TABLE)) {
            return "crafting_table";
        }
        if (s.is(Blocks.FURNACE)) {
            return "furnace";
        }
        if (s.is(Blocks.BLAST_FURNACE)) {
            return "smelter";
        }
        if (s.is(Blocks.SMOKER) || s.is(BlockTags.CAMPFIRES)) {
            return "cooking";
        }
        if (s.is(BlockTags.ANVIL)) {
            return "anvil";
        }
        if (s.is(Blocks.SMITHING_TABLE)) {
            return "smithing_table";
        }
        if (s.is(Blocks.GRINDSTONE)) {
            return "grindstone";
        }
        if (s.is(Blocks.STONECUTTER)) {
            return "stonecutter";
        }
        if (s.is(Blocks.LOOM)) {
            return "loom";
        }
        if (s.is(Blocks.CARTOGRAPHY_TABLE)) {
            return "cartography_table";
        }
        if (s.is(Blocks.BREWING_STAND)) {
            return "alchemy";
        }
        if (s.is(Blocks.ENCHANTING_TABLE)) {
            return "enchanting";
        }
        return null;
    }

    /**
     * Varre o raio em volta de {@code center} (cubo cortado pela esfera; altura limitada ao mundo) e os itens no chão.
     * {@code kinds} vazio = todos. Do mais perto para o mais longe, no máximo {@code limit} ({@code truncated} se
     * sobrou).
     */
    public static ObjectsResponse scan(ServerLevel level, String worldId, net.minecraft.world.phys.Vec3 center,
                                       double radius, Set<String> kinds, int limit) {
        List<WorldObject> found = new ArrayList<>();
        boolean blocks = kinds.isEmpty() || kinds.stream().anyMatch(k -> !"item".equals(k));
        double r2 = radius * radius;
        if (blocks) {
            int x0 = (int) Math.floor(center.x - radius);
            int x1 = (int) Math.floor(center.x + radius);
            int z0 = (int) Math.floor(center.z - radius);
            int z1 = (int) Math.floor(center.z + radius);
            int y0 = Math.max((int) Math.floor(center.y - radius), level.getMinY());
            int y1 = Math.min((int) Math.floor(center.y + radius), level.getMinY() + level.getHeight() - 1);
            BlockPos.MutableBlockPos pos = new BlockPos.MutableBlockPos();
            for (int cx = x0 >> 4; cx <= x1 >> 4; cx++) {
                for (int cz = z0 >> 4; cz <= z1 >> 4; cz++) {
                    LevelChunk chunk = level.getChunkSource().getChunkNow(cx, cz);
                    if (chunk == null) {
                        continue; // não carregado: não lê (nem carrega)
                    }
                    int ax = Math.max(x0, cx << 4);
                    int bx = Math.min(x1, (cx << 4) + 15);
                    int az = Math.max(z0, cz << 4);
                    int bz = Math.min(z1, (cz << 4) + 15);
                    int y = y0;
                    while (y <= y1) {
                        int sy = SectionPos.blockToSectionCoord(y);
                        int sectionEnd = Math.min(y1, (sy << 4) + 15);
                        LevelChunkSection section = chunk.getSection(chunk.getSectionIndex(y));
                        if (!section.hasOnlyAir() && section.maybeHas(WorldObjects::mayBeObject)) {
                            for (int yy = y; yy <= sectionEnd; yy++) {
                                for (int xx = ax; xx <= bx; xx++) {
                                    for (int zz = az; zz <= bz; zz++) {
                                        double dx = xx + 0.5 - center.x;
                                        double dy = yy + 0.5 - center.y;
                                        double dz = zz + 0.5 - center.z;
                                        double d2 = dx * dx + dy * dy + dz * dz;
                                        if (d2 > r2) {
                                            continue;
                                        }
                                        BlockState s = section.getBlockState(xx & 15, yy & 15, zz & 15);
                                        Kind kind = classify(s);
                                        if (kind == null || (!kinds.isEmpty() && !kinds.contains(kind.kind()))) {
                                            continue;
                                        }
                                        found.add(blockObject(level, pos.set(xx, yy, zz), s, kind, Math.sqrt(d2)));
                                    }
                                }
                            }
                        }
                        y = sectionEnd + 1;
                    }
                }
            }
        }
        if (kinds.isEmpty() || kinds.contains("item")) {
            AABB box = new AABB(center.x - radius, center.y - radius, center.z - radius,
                    center.x + radius, center.y + radius, center.z + radius);
            for (ItemEntity item : level.getEntitiesOfClass(ItemEntity.class, box, ItemEntity::isAlive)) {
                double d = item.position().distanceTo(center);
                if (d > radius) {
                    continue;
                }
                ItemStack stack = item.getItem();
                String id = BuiltInRegistries.ITEM.getKey(stack.getItem()).toString();
                found.add(WorldObject.newBuilder()
                        .setId(item.getStringUUID())
                        .setKind("item")
                        .setName(stack.getHoverName().getString())
                        .setPosition(vec(item.getX(), item.getY(), item.getZ()))
                        .setBase(id)
                        .setDistanceM(d)
                        .putExtra("item", Values.of(id + " x" + stack.getCount()))
                        .build());
            }
        }
        found.sort(Comparator.comparingDouble(WorldObject::getDistanceM).thenComparing(WorldObject::getId));
        ObjectsResponse.Builder out = ObjectsResponse.newBuilder().setWorld(worldId);
        if (found.size() > limit) {
            out.setTruncated(true);
            found = found.subList(0, limit);
        }
        return out.addAllObjects(found).build();
    }

    private static WorldObject blockObject(ServerLevel level, BlockPos pos, BlockState s, Kind kind, double distance) {
        String base = BuiltInRegistries.BLOCK.getKey(s.getBlock()).toString();
        WorldObject.Builder o = WorldObject.newBuilder()
                .setId(Interactables.blockId(pos))
                .setKind(kind.kind())
                .setName(s.getBlock().getName().getString())
                .setPosition(vec(pos.getX(), pos.getY(), pos.getZ()))
                .setState(stateOf(s, kind))
                .setBase(base)
                .setDistanceM(distance);
        if ("station".equals(kind.kind())) {
            o.putExtra("station", Values.of(kind.detail()));
        } else if ("door".equals(kind.kind())) {
            o.putExtra("door_type", Values.of(kind.detail()));
        }
        if (Interactables.isLocked(s)) {
            // Porta/alçapão de ferro: só abre com redstone.
            o.setLocked(true).setLockLevel("redstone");
        }
        // TODO(fase-8, minecraft): contêiner com LockCode (trancado por nome) também deveria vir locked.
        return o.build();
    }

    /** {@code open}/{@code closed}, {@code on}/{@code off}, {@code lit}/{@code unlit} ou "". */
    private static String stateOf(BlockState s, Kind kind) {
        if ("light".equals(kind.kind()) || ("station".equals(kind.kind()) && s.hasProperty(BlockStateProperties.LIT))) {
            if (s.hasProperty(BlockStateProperties.LIT)) {
                return s.getValue(BlockStateProperties.LIT) ? "lit" : "unlit";
            }
            return "lit"; // tocha, lanterna: sempre acesas
        }
        return Interactables.stateOf(s);
    }

    private static Vec3 vec(double x, double y, double z) {
        return Vec3.newBuilder().setX(x).setY(y).setZ(z).build();
    }

    /**
     * Complemento do 1.9: a {@code station} do craft serve no Minecraft? O craft (companheira e jogador) só fabrica na
     * mesa de trabalho (ou no inventário 2x2), então serve: vazio, {@code crafting_table}/{@code workbench} ou o id
     * {@code "block:x,y,z"} de uma mesa (a tarefa usa a mesa mais perto, como antes). Qualquer outra estação → falha
     * {@code no_station} (fundir é o {@code smelt} do jogador).
     */
    public static boolean craftStationOk(ServerLevel level, String station) {
        String t = station == null ? "" : station.trim().toLowerCase(Locale.ROOT);
        if (t.isEmpty() || "crafting_table".equals(t) || "workbench".equals(t) || "minecraft:crafting_table".equals(t)) {
            return true;
        }
        BlockPos pos = Interactables.parseBlockId(t);
        return pos != null && level.isLoaded(pos) && level.getBlockState(pos).is(Blocks.CRAFTING_TABLE);
    }

    /** Normaliza a lista de kinds do pedido (minúsculas, sem vazios). */
    public static Set<String> kinds(List<String> raw) {
        java.util.HashSet<String> out = new java.util.HashSet<>();
        for (String k : raw) {
            String t = k == null ? "" : k.trim().toLowerCase(Locale.ROOT);
            if (!t.isEmpty()) {
                out.add(t);
            }
        }
        return out;
    }
}
