package com.evmach.modbridge.client.hooks;

import com.evmach.modbridge.client.ClientRuntime;
import com.evmach.modbridge.client.PlayerController;
import com.evmach.modbridge.client.relay.ClientRelay;
import com.evmach.modbridge.client.voice.VoicePlayer;
import com.evmach.modbridge.core.Log;
import com.evmach.modbridge.core.ModBridgeCore;
import com.evmach.modbridge.features.client.autopilot.Autopilot;

import net.minecraft.client.Minecraft;
import net.minecraft.client.player.LocalPlayer;

/**
 * Pontos de entrada chamados pelos mixins do lado cliente. Sem tipos do loader (um futuro
 * {@code -javaagent} chama os mesmos métodos). Nunca deixa exceção escapar para o jogo.
 */
public final class ClientHooks {
    private static final long LOG_INTERVAL_MS = 10_000L;
    private static volatile boolean installed;

    private ClientHooks() {
    }

    /** Liga os hooks do cliente (chamado pelo ClientModInitializer). */
    public static void install() {
        ModBridgeCore.init("fabric");
        installed = true;
        Log.info("hooks do cliente instalados; o link SIDE_CLIENT abre ao entrar num mundo");
    }

    /** Minecraft#tick (HEAD), na thread do cliente. */
    public static void onClientTick(Minecraft minecraft) {
        if (!installed) {
            return;
        }
        try {
            ClientRuntime.onClientTick(minecraft);
        } catch (RuntimeException | LinkageError e) {
            Log.errorRateLimited("client-tick", LOG_INTERVAL_MS, "erro no tick do cliente: {}", e.toString());
        }
    }

    /**
     * ClientPacketListener#handleCustomPayload(CustomPacketPayload) (HEAD) com o payload
     * {@code modbridge:link} do relé multiplayer, já na thread do cliente: a voz das
     * companheiras vai direto ao som; o resto só enfileira.
     */
    public static void onRelayPayload(byte[] data) {
        try {
            if (!VoicePlayer.accept(Minecraft.getInstance(), data)) {
                ClientRelay.onPayload(data);
            }
        } catch (RuntimeException | LinkageError e) {
            Log.errorRateLimited("client-relay-payload", LOG_INTERVAL_MS, "erro recebendo payload do relé: {}",
                    e.toString());
        }
    }

    /**
     * MouseHandler#handleAccumulatedMovement (TAIL), todo quadro, depois de o mouse girar o jogador:
     * avança a mira suave do look. Caminho quente: sem giro em andamento, só um teste de null.
     */
    public static void onFrame(Minecraft minecraft) {
        if (!installed) {
            return;
        }
        try {
            PlayerController.onFrame(minecraft);
            VoicePlayer.onFrame(minecraft);
        } catch (RuntimeException | LinkageError e) {
            Log.errorRateLimited("client-frame", LOG_INTERVAL_MS, "erro na mira suave do cliente: {}", e.toString());
        }
        try {
            // Protocolo 1.7: a mira do piloto automático, depois da do look (prevalece durante uma ação).
            Autopilot.onFrame(minecraft);
        } catch (RuntimeException | LinkageError e) {
            Log.errorRateLimited("client-frame-autopilot", LOG_INTERVAL_MS, "erro na mira do piloto automático: {}",
                    e.toString());
        }
    }

    /**
     * Minecraft#continueAttack(Z)V (HEAD): true = o piloto automático está quebrando um bloco e o vanilla não deve
     * mexer na quebra (cancela o método).
     */
    public static boolean autopilotOwnsAttack() {
        if (!installed) {
            return false;
        }
        try {
            return Autopilot.ownsAttack();
        } catch (RuntimeException | LinkageError e) {
            Log.errorRateLimited("client-autopilot-attack", LOG_INTERVAL_MS, "erro consultando o piloto automático: {}",
                    e.toString());
            return false;
        }
    }

    /** LocalPlayer#aiStep, logo depois de ClientInput#tick: aplica o movimento vindo do ModBridge. */
    public static void onInputTick(LocalPlayer player) {
        if (!installed) {
            return;
        }
        try {
            PlayerController.onInputTick(player);
        } catch (RuntimeException | LinkageError e) {
            Log.errorRateLimited("client-input", LOG_INTERVAL_MS, "erro aplicando o input do cliente: {}",
                    e.toString());
        }
        try {
            // Protocolo 1.7: durante uma ação do piloto automático, as teclas dele substituem as outras.
            Autopilot.onInputTick(player);
        } catch (RuntimeException | LinkageError e) {
            Log.errorRateLimited("client-input-autopilot", LOG_INTERVAL_MS, "erro nas teclas do piloto automático: {}",
                    e.toString());
        }
    }
}
