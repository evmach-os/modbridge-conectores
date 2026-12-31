package com.evmach.modbridge.server.relay;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.attribute.FileTime;
import java.util.ArrayList;
import java.util.Collection;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Set;

import com.evmach.modbridge.core.Log;
import com.evmach.modbridge.relay.RelayGroups;
import com.google.gson.Gson;
import com.google.gson.GsonBuilder;
import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;

import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.ServerPlayer;

/**
 * {@code config/modbridge-server.json} (CONTRACTS.md §13.4): criado com os padrões na primeira vez,
 * recarregado quando o arquivo muda. Valores imutáveis; uma nova instância a cada recarga.
 */
public final class RelayConfig {
    public static final String FILE_NAME = "modbridge-server.json";
    public static final String POLICY_OWNER = "owner";
    public static final String POLICY_OPS_ONLY = "ops-only";
    public static final String POLICY_EVERYONE = "everyone";
    public static final String SCOPE_TRACKED = "tracked";
    public static final String SCOPE_ALL = "all";

    private static final Gson GSON = new GsonBuilder().setPrettyPrinting().disableHtmlEscaping().create();

    public final int formatVersion;
    public final String policy;
    public final int opLevelForGlobal;
    /** -1 = sem limite. */
    public final int maxCompanionsPerPlayer;
    /** -1 = sem limite. */
    public final int maxNpcsPerPlayer;
    public final String readScope;
    public final boolean hideCompanionFromVanillaClients;
    /**
     * Protocolo 1.4: o grupo {@code companion.mine} vem junto com os grupos base da {@code policy}
     * (padrão true). false = ninguém manda o companheiro minerar, a não ser quem estiver em {@code grant}.
     * Protocolo 1.6: vale também para as ações que mexem no terreno (craft, place; capacidade
     * {@code companion.craft}); protocolo 1.8: break_block (capacidade {@code companion.dig}).
     */
    public final boolean companionMine;
    /** Protocolo 1.10: o grupo {@code companion.voice} vem junto com os grupos base da {@code policy} (padrão true). */
    public final boolean companionVoice;
    /** Chave em minúsculas (nome ou UUID) -> grupos normalizados (sem "*"). */
    public final Map<String, Set<String>> grant;
    public final Map<String, Set<String>> deny;

    private RelayConfig(int formatVersion, String policy, int opLevelForGlobal, int maxCompanionsPerPlayer,
            int maxNpcsPerPlayer, String readScope, boolean hideCompanionFromVanillaClients, boolean companionMine,
            boolean companionVoice, Map<String, Set<String>> grant, Map<String, Set<String>> deny) {
        this.formatVersion = formatVersion;
        this.policy = policy;
        this.opLevelForGlobal = opLevelForGlobal;
        this.maxCompanionsPerPlayer = maxCompanionsPerPlayer;
        this.maxNpcsPerPlayer = maxNpcsPerPlayer;
        this.readScope = readScope;
        this.hideCompanionFromVanillaClients = hideCompanionFromVanillaClients;
        this.companionMine = companionMine;
        this.companionVoice = companionVoice;
        this.grant = grant;
        this.deny = deny;
    }

    /** Padrões de CONTRACTS.md §13.4. */
    public static RelayConfig defaults() {
        return new RelayConfig(1, POLICY_OWNER, 2, 2, 10, SCOPE_TRACKED, true, true, true, Map.of(), Map.of());
    }

    /** Caminho do arquivo: {@code <pasta do servidor>/config/modbridge-server.json}. */
    public static Path path(MinecraftServer server) {
        return server.getServerDirectory().resolve("config").resolve(FILE_NAME);
    }

    /** Última modificação do arquivo, ou null se não existe/erro. */
    public static FileTime modifiedTime(Path file) {
        try {
            return Files.exists(file) ? Files.getLastModifiedTime(file) : null;
        } catch (IOException e) {
            return null;
        }
    }

    /**
     * Lê o arquivo; se não existe, cria com os padrões. Erro de leitura/JSON: devolve {@code fallback}
     * (a config anterior) e registra o problema.
     */
    public static RelayConfig loadOrCreate(Path file, RelayConfig fallback) {
        if (!Files.exists(file)) {
            RelayConfig defaults = defaults();
            try {
                Files.createDirectories(file.getParent());
                Files.writeString(file, defaults.toJson(), StandardCharsets.UTF_8);
                Log.info("config do relé criada com os padrões em {}", file.toAbsolutePath());
            } catch (IOException e) {
                Log.warn("não foi possível criar {}: {} (usando os padrões)", file.toAbsolutePath(), e.toString());
            }
            return defaults;
        }
        try {
            String text = Files.readString(file, StandardCharsets.UTF_8);
            JsonElement root = JsonParser.parseString(text);
            if (!root.isJsonObject()) {
                throw new IllegalArgumentException("a raiz do JSON precisa ser um objeto");
            }
            return parse(root.getAsJsonObject());
        } catch (IOException | RuntimeException e) {
            Log.warn("config do relé inválida em {}: {} (mantendo a anterior)", file.toAbsolutePath(), e.toString());
            return fallback == null ? defaults() : fallback;
        }
    }

    private static RelayConfig parse(JsonObject o) {
        RelayConfig d = defaults();
        int format = intOf(o, "formatVersion", d.formatVersion);
        String policy = stringOf(o, "policy", d.policy).trim().toLowerCase(Locale.ROOT);
        if (!POLICY_OWNER.equals(policy) && !POLICY_OPS_ONLY.equals(policy) && !POLICY_EVERYONE.equals(policy)) {
            Log.warn("policy desconhecida '{}' em {} (usando '{}')", policy, FILE_NAME, POLICY_OWNER);
            policy = POLICY_OWNER;
        }
        int opLevel = Math.max(0, Math.min(4, intOf(o, "opLevelForGlobal", d.opLevelForGlobal)));
        int maxCompanions = Math.max(-1, intOf(o, "maxCompanionsPerPlayer", d.maxCompanionsPerPlayer));
        int maxNpcs = Math.max(-1, intOf(o, "maxNpcsPerPlayer", d.maxNpcsPerPlayer));
        String scope = stringOf(o, "readScope", d.readScope).trim().toLowerCase(Locale.ROOT);
        if (!SCOPE_TRACKED.equals(scope) && !SCOPE_ALL.equals(scope)) {
            Log.warn("readScope desconhecido '{}' em {} (usando '{}')", scope, FILE_NAME, SCOPE_TRACKED);
            scope = SCOPE_TRACKED;
        }
        boolean hide = boolOf(o, "hideCompanionFromVanillaClients", d.hideCompanionFromVanillaClients);
        boolean mine = boolOf(o, "companionMine", d.companionMine);
        return new RelayConfig(format, policy, opLevel, maxCompanions, maxNpcs, scope, hide, mine,
                boolOf(o, "companionVoice", d.companionVoice), groupMap(o, "grant"), groupMap(o, "deny"));
    }

    private static Map<String, Set<String>> groupMap(JsonObject o, String key) {
        Map<String, Set<String>> out = new LinkedHashMap<>();
        JsonElement e = o.get(key);
        if (e == null || e.isJsonNull()) {
            return out;
        }
        if (!e.isJsonObject()) {
            Log.warn("'{}' em {} precisa ser um objeto {\"NomeOuUUID\": [grupos]}", key, FILE_NAME);
            return out;
        }
        for (Map.Entry<String, JsonElement> entry : e.getAsJsonObject().entrySet()) {
            List<String> raw = new ArrayList<>();
            JsonElement v = entry.getValue();
            if (v.isJsonArray()) {
                for (JsonElement item : v.getAsJsonArray()) {
                    if (item.isJsonPrimitive()) {
                        raw.add(item.getAsString());
                    }
                }
            } else if (v.isJsonPrimitive()) {
                raw.add(v.getAsString());
            }
            for (String g : raw) {
                if (RelayGroups.normalize(g) == null) {
                    Log.warn("grupo desconhecido '{}' em {}.{} (válidos: {}, ou \"*\")", g, key, entry.getKey(),
                            RelayGroups.ALL);
                }
            }
            out.put(entry.getKey().trim().toLowerCase(Locale.ROOT), RelayGroups.expand(raw));
        }
        return out;
    }

    private static int intOf(JsonObject o, String key, int fallback) {
        JsonElement e = o.get(key);
        try {
            return e != null && e.isJsonPrimitive() ? e.getAsInt() : fallback;
        } catch (RuntimeException ex) {
            return fallback;
        }
    }

    private static String stringOf(JsonObject o, String key, String fallback) {
        JsonElement e = o.get(key);
        return e != null && e.isJsonPrimitive() ? e.getAsString() : fallback;
    }

    private static boolean boolOf(JsonObject o, String key, boolean fallback) {
        JsonElement e = o.get(key);
        try {
            return e != null && e.isJsonPrimitive() ? e.getAsBoolean() : fallback;
        } catch (RuntimeException ex) {
            return fallback;
        }
    }

    /** JSON no formato de CONTRACTS.md §13.4. */
    public String toJson() {
        JsonObject o = new JsonObject();
        o.addProperty("formatVersion", formatVersion);
        o.addProperty("policy", policy);
        o.addProperty("opLevelForGlobal", opLevelForGlobal);
        o.addProperty("maxCompanionsPerPlayer", maxCompanionsPerPlayer);
        o.addProperty("maxNpcsPerPlayer", maxNpcsPerPlayer);
        o.addProperty("readScope", readScope);
        o.addProperty("hideCompanionFromVanillaClients", hideCompanionFromVanillaClients);
        o.addProperty("companionMine", companionMine);
        o.addProperty("companionVoice", companionVoice);
        o.add("grant", groupsJson(grant));
        o.add("deny", groupsJson(deny));
        return GSON.toJson(o) + System.lineSeparator();
    }

    private static JsonObject groupsJson(Map<String, Set<String>> map) {
        JsonObject o = new JsonObject();
        for (Map.Entry<String, Set<String>> entry : map.entrySet()) {
            JsonArray arr = new JsonArray();
            for (String g : entry.getValue()) {
                arr.add(g);
            }
            o.add(entry.getKey(), arr);
        }
        return o;
    }

    // ---------------------------------------------------------------- permissões

    /** Nível de op do jogador (0 = não é op, até 4), pela API de permissões do 26.x. */
    public static int opLevel(MinecraftServer server, ServerPlayer player) {
        try {
            return server.getProfilePermissions(player.nameAndId()).level().id();
        } catch (RuntimeException e) {
            return 0;
        }
    }

    /**
     * Grupos concedidos ao jogador: base pela {@code policy} (e nível de op; {@code companion.mine} junto
     * com {@code companion}, se {@code companionMine}; {@code companion.voice}, se {@code companionVoice}), mais {@code grant}, menos {@code deny};
     * {@code self} sempre presente.
     */
    public Set<String> evaluate(MinecraftServer server, ServerPlayer player) {
        int op = opLevel(server, player);
        boolean global = op >= opLevelForGlobal && op > 0;
        Set<String> groups = new LinkedHashSet<>();
        groups.add(RelayGroups.SELF);
        switch (policy) {
            case POLICY_EVERYONE -> groups.addAll(RelayGroups.ALL);
            case POLICY_OPS_ONLY -> {
                if (global) {
                    groups.addAll(RelayGroups.ALL);
                }
            }
            default -> {
                groups.add(RelayGroups.COMPANION);
                groups.add(RelayGroups.COMPANION_MINE);
                groups.add(RelayGroups.COMPANION_VOICE);
                groups.add(RelayGroups.NPC_OWN);
                if (global) {
                    groups.addAll(RelayGroups.ALL);
                }
            }
        }
        if (!companionMine) {
            groups.remove(RelayGroups.COMPANION_MINE);
        }
        if (!companionVoice) {
            groups.remove(RelayGroups.COMPANION_VOICE);
        }
        String name = player.getName().getString().toLowerCase(Locale.ROOT);
        String uuid = player.getStringUUID().toLowerCase(Locale.ROOT);
        groups.addAll(lookup(grant, name, uuid));
        groups.removeAll(lookup(deny, name, uuid));
        groups.add(RelayGroups.SELF);
        return RelayGroups.canonical(groups);
    }

    private static Collection<String> lookup(Map<String, Set<String>> map, String name, String uuid) {
        Set<String> out = new LinkedHashSet<>();
        Set<String> byName = map.get(name);
        if (byName != null) {
            out.addAll(byName);
        }
        Set<String> byUuid = map.get(uuid);
        if (byUuid != null) {
            out.addAll(byUuid);
        }
        return out;
    }

    public boolean readAll(Set<String> groups) {
        return SCOPE_ALL.equals(readScope) || groups.contains(RelayGroups.READ_ALL);
    }
}
