package com.evmach.modbridge.features.companion;

import com.mojang.serialization.Codec;
import com.mojang.serialization.codecs.RecordCodecBuilder;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.WeakHashMap;
import net.minecraft.core.BlockPos;
import net.minecraft.resources.Identifier;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.util.datafix.DataFixTypes;
import net.minecraft.world.level.saveddata.SavedData;
import net.minecraft.world.level.saveddata.SavedDataType;

/**
 * Zonas onde o parceiro não quebra nada, por dimensão (salvas com o mundo em
 * {@code <dimensão>/data/modbridge/protected_zones.dat}): esferas com um id, um centro e um raio. Lugares marcados
 * pelo host (base, plantação, mina do jogador...). A zona em volta da cama/ponto de renascimento do dono não fica
 * aqui: é calculada na hora ({@link CompanionBreakRules}).
 *
 * <p>Por ora só a API ({@link #add}, {@link #remove}, {@link #list}); ainda não há comando de protocolo.
 */
public final class ProtectedZones extends SavedData {
    /** Raio máximo de uma zona (blocos). */
    public static final int MAX_RADIUS = 256;

    /** Uma zona: esfera de raio {@code radius} em volta de {@code center}. */
    public record Zone(String id, BlockPos center, int radius) {
        static final Codec<Zone> CODEC = RecordCodecBuilder.create(i -> i.group(
                Codec.STRING.fieldOf("id").forGetter(Zone::id),
                BlockPos.CODEC.fieldOf("center").forGetter(Zone::center),
                Codec.INT.fieldOf("radius").forGetter(Zone::radius)).apply(i, Zone::new));

        public boolean contains(BlockPos pos) {
            return pos.distSqr(this.center) <= (double) this.radius * this.radius;
        }
    }

    private static final Codec<ProtectedZones> CODEC = Zone.CODEC.listOf().fieldOf("zones").codec()
            .xmap(list -> new ProtectedZones(list), zones -> List.copyOf(zones.zones.values()));

    static final SavedDataType<ProtectedZones> TYPE = new SavedDataType<>(
            Identifier.fromNamespaceAndPath("modbridge", "protected_zones"), () -> new ProtectedZones(), CODEC,
            DataFixTypes.SAVED_DATA_COMMAND_STORAGE);

    private static final Map<ServerLevel, ProtectedZones> BY_LEVEL = new WeakHashMap<>();

    private final Map<String, Zone> zones = new LinkedHashMap<>();

    public ProtectedZones() {
    }

    private ProtectedZones(List<Zone> saved) {
        for (Zone z : saved) {
            this.zones.put(z.id(), z);
        }
    }

    static ProtectedZones get(ServerLevel level) {
        ProtectedZones data = BY_LEVEL.get(level);
        if (data == null) {
            data = level.getDataStorage().computeIfAbsent(TYPE);
            BY_LEVEL.put(level, data);
        }
        return data;
    }

    /** Cria (ou troca) a zona {@code id}: raio de 1 a {@link #MAX_RADIUS}. */
    public static void add(ServerLevel level, String id, BlockPos center, int radius) {
        if (id == null || id.isBlank()) {
            throw new IllegalArgumentException("zone id is required");
        }
        ProtectedZones data = get(level);
        data.zones.put(id, new Zone(id, center.immutable(), Math.max(1, Math.min(MAX_RADIUS, radius))));
        data.setDirty();
    }

    /** Tira a zona {@code id}. true se existia. */
    public static boolean remove(ServerLevel level, String id) {
        ProtectedZones data = get(level);
        boolean had = data.zones.remove(id) != null;
        if (had) {
            data.setDirty();
        }
        return had;
    }

    /** As zonas desta dimensão. */
    public static List<Zone> list(ServerLevel level) {
        return List.copyOf(get(level).zones.values());
    }

    /** A primeira zona que contém {@code pos}, ou null. O(zonas). */
    public static Zone at(ServerLevel level, BlockPos pos) {
        ProtectedZones data = get(level);
        if (data.zones.isEmpty()) {
            return null;
        }
        for (Zone z : data.zones.values()) {
            if (z.contains(pos)) {
                return z;
            }
        }
        return null;
    }
}
