package com.evmach.modbridge.features;

import com.evmach.modbridge.features.companion.CompanionCommands;
import com.evmach.modbridge.features.companion.CompanionCrafting;
import com.evmach.modbridge.features.companion.CompanionEntities;
import com.evmach.modbridge.features.companion.CompanionRegistry;
import com.evmach.modbridge.features.perception.PerceptionService;
import com.evmach.modbridge.features.perception.SoundTracker;
import com.evmach.modbridge.features.player.PlayerTaskServer;
import net.minecraft.server.MinecraftServer;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;

/**
 * Parte "features" do mod (CONTRACTS.md §10.2): companheiro "player 2" e percepção.
 * O núcleo chama estes três métodos.
 */
public final class Features {
    private static final Logger LOG = LoggerFactory.getLogger("modbridge-features");

    private static boolean initialized;
    private static boolean tickFailureLogged;

    private Features() {
    }

    /** Chamado no ModInitializer.onInitialize: registra a entidade, atributos e handlers. */
    public static void init() {
        if (initialized) {
            return;
        }
        initialized = true;
        // Normalmente o tipo já foi registrado pelo EntityTypesMixin (antes do congelamento dos
        // registros); isto só confirma, ou registra se o registro ainda estiver aberto.
        CompanionEntities.register();
        if (!CompanionEntities.isRegistered()) {
            LOG.error("[ModBridge] modbridge:companion não está registrado; comandos de companheiro vão responder UNAVAILABLE");
        }
        // Os atributos padrão vêm do DefaultAttributesMixin (sem Fabric API).
        CompanionCommands.register();
        PerceptionService.register();
        // Protocolo 1.7: lado servidor do piloto automático do protagonista (player.tasks: path, craft, smelt, scan).
        PlayerTaskServer.register();
        LOG.info("[ModBridge] features prontas (companheiro + percepção + piloto automático)");
    }

    /** Chamado a cada tick do servidor (fim do tick), na thread do servidor. */
    public static void onServerTick(MinecraftServer server) {
        try {
            CompanionRegistry.prune();
            SoundTracker.tick(server);
            PerceptionService.tick(server);
            // Índice de receitas do parceiro: montado ao abrir o servidor (e após /reload) em pedaços de ~2 ms.
            CompanionCrafting.tickIndex(server);
        } catch (RuntimeException e) {
            if (!tickFailureLogged) {
                tickFailureLogged = true;
                LOG.error("[ModBridge] erro no tick das features (avisado uma vez)", e);
            }
        }
        try {
            // Piloto automático (protocolo 1.7): consultas em pedaços (~5 ms por tick no total) e fundições.
            PlayerTaskServer.tick(server);
        } catch (RuntimeException e) {
            LOG.error("[ModBridge] erro no tick do piloto automático", e);
        }
    }

    /**
     * Servidor integrado pausado (o mundo não tica): só as respostas adiadas do piloto automático continuam, para
     * não deixarem o host esperando o fim da pausa.
     */
    public static void onServerPausedTick(MinecraftServer server) {
        try {
            PlayerTaskServer.tickPaused(server);
        } catch (RuntimeException e) {
            LOG.error("[ModBridge] erro no tick (pausado) do piloto automático", e);
        }
    }

    /** Chamado quando o servidor para (limpa estado). */
    public static void onServerStopped() {
        CompanionRegistry.clear();
        SoundTracker.clear();
        PerceptionService.clear();
        CompanionCrafting.clearIndex();
        PlayerTaskServer.clear();
        tickFailureLogged = false;
    }
}
