package com.evmach.modbridge.core;

import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.UUID;
import java.util.concurrent.CopyOnWriteArrayList;
import java.util.function.Supplier;

import com.evmach.modbridge.link.GameLinkConnection;
import com.evmach.modbridge.link.LinkAddress;
import com.evmach.modbridge.protocol.v1.Capability;
import com.evmach.modbridge.protocol.v1.Hello;
import com.evmach.modbridge.protocol.v1.ProtocolVersion;
import com.evmach.modbridge.protocol.v1.Side;
import com.evmach.modbridge.protocol.v1.Value;

import net.minecraft.SharedConstants;
import net.minecraft.WorldVersion;

/**
 * Núcleo do shim, independente do loader: identidade da instância, versão, montagem do Hello e
 * registro dos links ativos. Nada aqui usa tipos do Fabric; um futuro ponto de entrada
 * {@code -javaagent} usa estas mesmas classes.
 */
public final class ModBridgeCore {
    public static final String GAME = "minecraft";
    /** A versão da tag, gravada pelo Gradle em {@code modbridge-versao.txt} (docs/VERSOES.md). */
    public static final String SHIM_VERSION = readVersion();
    public static final int PROTOCOL_MAJOR = 1;
    /**
     * 1.1: CapabilitiesUpdate (ShimMessage.capabilities) e relé multiplayer (CONTRACTS.md §13);
     * 1.2: parâmetros de entidade (§14); 1.3: inventário do protagonista (get_inventory, select_slot,
     * swap_hands) e mira suave do look (duration_ms); 1.4: equipamento, inventário e mineração do
     * companheiro (get_companion_inventory, equip, mine; evento companion.item_received); 1.5: nome do
     * companheiro (ação rename); 1.6: parceiro autônomo (craft, place, explore, obtain, staircase; evento
     * companion.task_progress) e expressões (expression); 1.7: piloto automático do protagonista (Player.Task:
     * path, walk, mine_block, place, eat, collect, craft, smelt, scan, stop; eventos player.task_progress e
     * player.task_finished); 1.8: primitivas (World.GetBlocks; companheiro break_block, walk e place.face) e
     * aposentadoria das macros (mine, explore, obtain, staircase, scan, construção de caminho); 1.9 (§22):
     * companheiro wait, interact e appearance, jogador activate, eventos companion.downed/recovered/lost e
     * control_released/restored (regra de controle); 1.10 (§25): voz da companheira pelo jogo (ação voice);
     * 1.11: boca, emoção e volume na hora na voz (mouth, emotion, set_volume); 1.12: estado em memória compartilhada
     * (§8.3); 1.13 e 1.14: realidade virtual, e 1.15: progresso do co-op, que o Minecraft não declara. O relé cliente↔servidor só
     * compara o major, então mods 1.2 a 1.15 continuam se entendendo no multiplayer.
     */
    public static final int PROTOCOL_MINOR = 15;
    public static final String FALLBACK_GAME_VERSION = "26.4.1";

    /** Um UUID por JVM: o bridge junta os lados cliente e servidor numa sessão só. */
    private static final String INSTANCE_ID = UUID.randomUUID().toString();
    private static final List<GameLinkConnection> LINKS = new CopyOnWriteArrayList<>();

    private static volatile String loader = "unknown";
    private static volatile boolean initialized;
    private static volatile String gameVersion;

    private ModBridgeCore() {
    }

    /** Inicializa o núcleo (idempotente). {@code loaderName}: "fabric", "javaagent"... */
    public static synchronized void init(String loaderName) {
        if (initialized) {
            return;
        }
        initialized = true;
        loader = loaderName == null ? "unknown" : loaderName;
        Thread hook = new Thread(ModBridgeCore::shutdownAll, "ModBridge-shutdown");
        try {
            Runtime.getRuntime().addShutdownHook(hook);
        } catch (IllegalStateException | SecurityException e) {
            Log.warn("não foi possível registrar o shutdown hook: {}", e.toString());
        }
        Log.info("núcleo {} iniciado (loader {}, instância {}, Game Link {})", SHIM_VERSION, loader, INSTANCE_ID,
                LinkAddress.resolve());
    }

    public static String instanceId() {
        return INSTANCE_ID;
    }

    public static String loader() {
        return loader;
    }

    /** Versão do Minecraft (SharedConstants/DetectedVersion), com fallback para 26.4.1. */
    public static String gameVersion() {
        String v = gameVersion;
        if (v != null) {
            return v;
        }
        try {
            WorldVersion wv = SharedConstants.getCurrentVersion();
            if (wv != null) {
                v = wv.name();
                if (v == null || v.isEmpty()) {
                    v = wv.id();
                }
            }
        } catch (Throwable t) {
            Log.debug("versão do jogo indisponível: {}", t.toString());
        }
        if (v == null || v.isEmpty()) {
            return FALLBACK_GAME_VERSION;
        }
        gameVersion = v;
        return v;
    }

    public static int processId() {
        try {
            return (int) ProcessHandle.current().pid();
        } catch (UnsupportedOperationException e) {
            return 0;
        }
    }

    /** Monta o Hello de um lado. */
    public static Hello hello(Side side, List<Capability> capabilities, Map<String, Value> extra) {
        Hello.Builder b = Hello.newBuilder()
                .setProtocolVersion(ProtocolVersion.newBuilder().setMajor(PROTOCOL_MAJOR).setMinor(PROTOCOL_MINOR))
                .setGame(GAME)
                .setGameVersion(gameVersion())
                .setSide(side)
                .setInstanceId(INSTANCE_ID)
                .addAllCapabilities(capabilities)
                .setShimVersion(SHIM_VERSION)
                .setProcessId(processId())
                .putExtra("loader", Values.of(loader));
        if (extra != null) {
            b.putAllExtra(extra);
        }
        return b.build();
    }

    /** Cria (sem iniciar) um link para um lado, com o endereço configurado. */
    public static GameLinkConnection newLink(Side side, String label, Supplier<Hello> helloFactory) {
        return new GameLinkConnection(side, label, LinkAddress.resolve(), helloFactory);
    }

    public static void registerLink(GameLinkConnection link) {
        if (link != null && !LINKS.contains(link)) {
            LINKS.add(link);
        }
    }

    public static void unregisterLink(GameLinkConnection link) {
        LINKS.remove(link);
    }

    public static List<GameLinkConnection> links() {
        return List.copyOf(LINKS);
    }

    /** Linhas de status (versão + cada link), para logs e /modbridge status. */
    public static List<String> statusLines() {
        List<String> lines = new ArrayList<>();
        lines.add("ModBridge " + SHIM_VERSION + " (Minecraft " + gameVersion() + ", loader " + loader
                + ", instância " + INSTANCE_ID + ")");
        List<GameLinkConnection> links = links();
        if (links.isEmpty()) {
            lines.add("nenhum link ativo (endereço " + LinkAddress.resolve() + ")");
        }
        for (GameLinkConnection link : links) {
            lines.add(link.status());
        }
        return lines;
    }

    private static void shutdownAll() {
        List<GameLinkConnection> links = links();
        for (GameLinkConnection link : links) {
            link.stop("jvm encerrando");
        }
        for (GameLinkConnection link : links) {
            link.awaitTermination(300L);
        }
    }

    private static String readVersion() {
        try (var in = ModBridgeCore.class.getResourceAsStream("/modbridge-versao.txt")) {
            return in == null ? "0.0.0-dev" : new String(in.readAllBytes(), java.nio.charset.StandardCharsets.UTF_8).trim();
        } catch (java.io.IOException e) {
            return "0.0.0-dev";
        }
    }
}
