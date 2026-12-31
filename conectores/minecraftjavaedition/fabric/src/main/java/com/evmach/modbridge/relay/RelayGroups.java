package com.evmach.modbridge.relay;

import java.util.ArrayList;
import java.util.Collection;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Locale;
import java.util.Set;

import com.evmach.modbridge.core.Capabilities;
import com.evmach.modbridge.core.Values;
import com.evmach.modbridge.protocol.v1.Capability;

/**
 * Grupos de permissão do relé multiplayer (CONTRACTS.md §13.4) e o mapeamento grupo -> capacidades
 * (CONTRACTS.md §4) declaradas pelo link cliente quando o servidor concede o grupo.
 */
public final class RelayGroups {
    /**
     * O próprio personagem (andar, olhar, pular, usar, atacar, chat — tudo do lado cliente): sempre
     * concedido, não pode ser negado. Teleportar a si mesmo NÃO faz parte (exige {@link #WORLD}): não é
     * movimento natural e seria trapaça num servidor survival.
     */
    public static final String SELF = "self";
    /** Criar/controlar/remover os próprios companheiros. */
    public static final String COMPANION = "companion";
    /**
     * Protocolo 1.4: mandar o próprio companheiro minerar (ação {@code mine}, junto com {@link #COMPANION}).
     * Protocolo 1.6: também as ações que mexem no terreno (craft, place); protocolo 1.8: break_block (as macros mine,
     * explore, obtain e staircase foram aposentadas).
     * Concedido por padrão com {@code companion}; o admin desliga com {@code "companionMine": false} na
     * config ou por jogador em {@code deny}.
     */
    public static final String COMPANION_MINE = "companion.mine";
    /**
     * Protocolo 1.10: a voz do próprio companheiro tocada para quem está perto (ação {@code voice}, junto com
     * {@link #COMPANION}). Concedido por padrão com {@code companion}; o admin desliga com
     * {@code "companionVoice": false} na config ou por jogador em {@code deny}.
     */
    public static final String COMPANION_VOICE = "companion.voice";
    /** Criar NPCs e controlar os que criou. */
    public static final String NPC_OWN = "npc.own";
    /** Controlar qualquer NPC (inclusive companheiros alheios). */
    public static final String NPC_ANY = "npc.any";
    /** Hora, clima, blocos, remover entidades dos outros, spawn sem restrição. */
    public static final String WORLD = "world";
    /** Teleportar (e animar) outros jogadores. */
    public static final String PLAYER_OTHERS = "player.others";
    /** Ler além do que o servidor rastreia para o jogador. */
    public static final String READ_ALL = "read.all";

    /** Todos os grupos, na ordem canônica. */
    public static final List<String> ALL = List.of(SELF, COMPANION, COMPANION_MINE, COMPANION_VOICE, NPC_OWN, NPC_ANY, WORLD,
            PLAYER_OTHERS, READ_ALL);

    /** Leituras (sempre disponíveis pelo relé, filtradas pelo escopo de leitura). */
    private static final List<String> READ_CAPABILITIES = List.of(
            // Protocolo 1.8: world.blocks (get_blocks) é leitura, como world.query. Complemento do 1.9: world.objects.
            "player.query", "world.query", "world.blocks", "world.objects", "npc.query", "npc.goals",
            "perception.vision", "perception.hearing",
            "events.entity", "events.perception", "events.companion");

    private static final List<String> NPC_CONTROL = List.of(
            "npc.move_to", "npc.follow", "npc.attack", "npc.look_at", "npc.animation", "npc.say");

    private RelayGroups() {
    }

    /** Normaliza um nome de grupo da config ("World" -> "world"); null se desconhecido. "*"/"all" = todos. */
    public static String normalize(String raw) {
        if (raw == null) {
            return null;
        }
        String g = raw.trim().toLowerCase(Locale.ROOT);
        return ALL.contains(g) || "*".equals(g) || "all".equals(g) ? g : null;
    }

    /** Expande "*"/"all" e descarta desconhecidos, mantendo a ordem canônica. */
    public static Set<String> expand(Collection<String> groups) {
        Set<String> out = new LinkedHashSet<>();
        for (String raw : groups) {
            String g = normalize(raw);
            if (g == null) {
                continue;
            }
            if ("*".equals(g) || "all".equals(g)) {
                out.addAll(ALL);
            } else {
                out.add(g);
            }
        }
        return canonical(out);
    }

    /** Mesmo conjunto, na ordem canônica de {@link #ALL}. */
    public static Set<String> canonical(Collection<String> groups) {
        Set<String> out = new LinkedHashSet<>();
        for (String g : ALL) {
            if (groups.contains(g)) {
                out.add(g);
            }
        }
        return out;
    }

    /** Nomes das capacidades concedidas por estes grupos (sem as do lado cliente). */
    public static Set<String> capabilityNames(Collection<String> groups) {
        Set<String> names = new LinkedHashSet<>(READ_CAPABILITIES);
        // Protocolo 1.7: tarefas do piloto automático no servidor (path, craft, smelt, stop) — sempre do
        // próprio jogador (grupo self, sempre concedido; o RelayGuard usa o jogador da sessão).
        names.add("player.tasks");
        // player.teleport: só com quem pode teleportar algo (as próprias entidades, outros jogadores
        // ou o mundo). Teleportar a si mesmo exige "world" (conferido no RelayGuard).
        if (groups.contains(WORLD) || groups.contains(PLAYER_OTHERS)
                || groups.contains(COMPANION) || groups.contains(NPC_OWN)) {
            names.add("player.teleport");
        }
        if (groups.contains(COMPANION)) {
            names.add("companion.spawn");
            names.add("companion.control");
            // Protocolo 1.4: get_companion_inventory e equip dos próprios companheiros.
            names.add("companion.inventory");
            if (groups.contains(COMPANION_MINE)) {
                // Protocolo 1.6: craft/place mexem no terreno; protocolo 1.8: break_block (companion.dig). As
                // capacidades companion.mine/companion.explore foram aposentadas no 1.8 (o grupo mantém o nome).
                names.add("companion.craft");
                names.add("companion.dig");
            }
            if (groups.contains(COMPANION_VOICE)) {
                names.add("companion.voice");
            }
        }
        if (groups.contains(NPC_OWN)) {
            names.add("world.spawn");
            names.add("world.despawn");
            names.addAll(NPC_CONTROL);
        }
        if (groups.contains(NPC_ANY)) {
            names.addAll(NPC_CONTROL);
        }
        if (groups.contains(WORLD)) {
            names.add("world.time");
            names.add("world.weather");
            names.add("world.block");
            names.add("world.spawn");
            names.add("world.despawn");
        }
        return names;
    }

    /**
     * Capacidades (com params, iguais às do lado servidor) concedidas por estes grupos, marcadas com
     * {@code params["via"] = "relay"} e o escopo de leitura nas de leitura.
     */
    public static List<Capability> capabilities(Collection<String> groups, String readScope) {
        Set<String> names = capabilityNames(groups);
        boolean readAll = groups.contains(READ_ALL) || "all".equals(readScope);
        List<Capability> out = new ArrayList<>();
        for (Capability cap : Capabilities.server()) {
            if (!names.contains(cap.getName())) {
                continue;
            }
            Capability.Builder b = cap.toBuilder().putParams("via", Values.of("relay"));
            if (READ_CAPABILITIES.contains(cap.getName())) {
                b.putParams("read_scope", Values.of(readAll ? "all" : "tracked"));
            }
            out.add(b.build());
        }
        return out;
    }
}
