package com.evmach.modbridge.features.companion;

import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.UUID;
import java.util.concurrent.ConcurrentHashMap;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.entity.EntityType;

/** Companheiros vivos no servidor (os que tickaram recentemente). Só na thread do servidor. */
public final class CompanionRegistry {
    private static final Map<UUID, CompanionEntity> LIVE = new ConcurrentHashMap<>();

    private CompanionRegistry() {
    }

    static void track(CompanionEntity companion) {
        LIVE.put(companion.getUUID(), companion);
    }

    /** Remove os que saíram do mundo. Chamado a cada tick do servidor. */
    public static void prune() {
        LIVE.values().removeIf(c -> c.isRemoved() || !c.isAlive());
    }

    /** Companheiros que estão tickando (usados como observadores de percepção). */
    public static List<CompanionEntity> ticking() {
        return new ArrayList<>(LIVE.values());
    }

    /** Todos os companheiros carregados em todos os níveis (varredura completa). */
    public static List<CompanionEntity> all(MinecraftServer server) {
        List<CompanionEntity> out = new ArrayList<>();
        EntityType<CompanionEntity> type = CompanionEntities.type();
        if (type == null) {
            return out;
        }
        for (ServerLevel level : server.getAllLevels()) {
            for (CompanionEntity c : level.getEntities(type, e -> e.isAlive())) {
                out.add(c);
            }
        }
        return out;
    }

    public static void clear() {
        LIVE.clear();
    }
}
