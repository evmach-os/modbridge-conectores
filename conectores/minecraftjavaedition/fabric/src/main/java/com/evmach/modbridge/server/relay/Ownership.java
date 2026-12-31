package com.evmach.modbridge.server.relay;

import java.util.HashMap;
import java.util.LinkedHashSet;
import java.util.Map;
import java.util.Set;
import java.util.UUID;

import com.evmach.modbridge.server.EntityMapper;
import com.evmach.modbridge.server.OwnedEntity;

import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.entity.Entity;

/**
 * Dono de entidades no relé: companheiros têm dono próprio ({@link OwnedEntity}); NPCs criados pelo
 * relé recebem a tag de entidade persistente {@code modbridge.owner:<uuid>}.
 */
public final class Ownership {
    public static final String OWNER_TAG_PREFIX = "modbridge.owner:";

    private Ownership() {
    }

    /** Dono da entidade (companheiro ou tag de dono), ou null. */
    public static UUID ownerOf(Entity entity) {
        if (entity == null) {
            return null;
        }
        if (entity instanceof OwnedEntity owned) {
            UUID owner = owned.modbridgeOwnerId();
            if (owner != null) {
                return owner;
            }
        }
        for (String tag : entity.entityTags()) {
            if (tag.startsWith(OWNER_TAG_PREFIX)) {
                UUID owner = EntityMapper.parseUuid(tag.substring(OWNER_TAG_PREFIX.length()));
                if (owner != null) {
                    return owner;
                }
            }
        }
        return null;
    }

    public static boolean isOwnedBy(Entity entity, UUID player) {
        return player != null && player.equals(ownerOf(entity));
    }

    /** Marca a entidade como do jogador (tag persistente no NBT da entidade). */
    public static void tagOwner(Entity entity, UUID player) {
        entity.addTag(OWNER_TAG_PREFIX + player);
    }

    /** Companheiros vivos (carregados) do jogador. */
    public static int countCompanions(MinecraftServer server, UUID player) {
        int n = 0;
        for (ServerLevel level : server.getAllLevels()) {
            for (Entity e : level.getAllEntities()) {
                if (e.isAlive() && EntityMapper.isCompanion(e) && isOwnedBy(e, player)) {
                    n++;
                }
            }
        }
        return n;
    }

    /** NPCs vivos (carregados) criados pelo jogador pelo relé (sem contar companheiros). */
    public static int countNpcs(MinecraftServer server, UUID player) {
        int n = 0;
        for (ServerLevel level : server.getAllLevels()) {
            for (Entity e : level.getAllEntities()) {
                if (e.isAlive() && !EntityMapper.isCompanion(e) && isOwnedBy(e, player)) {
                    n++;
                }
            }
        }
        return n;
    }

    /** Uma varredura: dono -> ids (UUID em texto) das entidades carregadas dele. */
    public static Map<UUID, Set<String>> ownedByAll(MinecraftServer server) {
        Map<UUID, Set<String>> out = new HashMap<>();
        for (ServerLevel level : server.getAllLevels()) {
            for (Entity e : level.getAllEntities()) {
                if (!e.isAlive()) {
                    continue;
                }
                UUID owner = ownerOf(e);
                if (owner != null) {
                    out.computeIfAbsent(owner, k -> new LinkedHashSet<>()).add(e.getStringUUID());
                }
            }
        }
        return out;
    }
}
