package com.evmach.modbridge.hooks;

import com.evmach.modbridge.core.Log;
import com.evmach.modbridge.server.EntityEvents;
import com.evmach.modbridge.server.ServerRuntime;
import com.evmach.modbridge.server.relay.RelayServer;

import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.world.damagesource.DamageSource;
import net.minecraft.world.entity.LivingEntity;
import net.minecraft.world.entity.Mob;

/**
 * Pontos de entrada chamados pelos mixins do lado servidor. Fachada fina e sem tipos do loader:
 * um futuro agente {@code -javaagent} chama estes mesmos métodos. Nunca deixa exceção escapar
 * para o código do jogo.
 */
public final class ServerHooks {
    private static final long LOG_INTERVAL_MS = 10_000L;

    private ServerHooks() {
    }

    public static void onServerStarted(MinecraftServer server) {
        try {
            ServerRuntime.onServerStarted(server);
        } catch (RuntimeException | LinkageError e) {
            Log.error("falha ao iniciar o lado servidor: {}", e.toString());
        }
    }

    public static void onServerTick(MinecraftServer server) {
        try {
            ServerRuntime.onServerTick(server);
        } catch (RuntimeException | LinkageError e) {
            Log.errorRateLimited("server-tick", LOG_INTERVAL_MS, "erro no tick do servidor: {}", e.toString());
        }
    }

    public static void onServerStopping(MinecraftServer server) {
        try {
            ServerRuntime.onServerStopping(server);
        } catch (RuntimeException | LinkageError e) {
            Log.error("falha ao parar o lado servidor: {}", e.toString());
        }
    }

    /** LivingEntity#die (HEAD, só quando a morte é nova) e ServerPlayer#die (HEAD). */
    public static void onLivingDie(LivingEntity entity, DamageSource source) {
        if (!(entity.level() instanceof ServerLevel)) {
            return;
        }
        try {
            EntityEvents.onDied(entity, source);
        } catch (RuntimeException e) {
            Log.errorRateLimited("event-died", LOG_INTERVAL_MS, "erro no evento entity.died: {}", e.toString());
        }
    }

    /** LivingEntity#hurtServer (HEAD). */
    public static void onHurtStart(LivingEntity entity) {
        try {
            EntityEvents.onHurtStart(entity);
        } catch (RuntimeException e) {
            Log.errorRateLimited("event-hurt-start", LOG_INTERVAL_MS, "erro no evento entity.damaged: {}", e.toString());
        }
    }

    /** LivingEntity#hurtServer (RETURN). */
    public static void onHurtEnd(LivingEntity entity, DamageSource source, float amount, boolean applied) {
        try {
            EntityEvents.onHurtEnd(entity, source, amount, applied);
        } catch (RuntimeException e) {
            Log.errorRateLimited("event-hurt-end", LOG_INTERVAL_MS, "erro no evento entity.damaged: {}", e.toString());
        }
    }

    /** Mob#setTarget (TAIL), com o alvo antes e depois. Só emite quando mudou. */
    public static void onTargetSet(Mob mob, LivingEntity before, LivingEntity after) {
        if (before == after || !(mob.level() instanceof ServerLevel)) {
            return;
        }
        try {
            EntityEvents.onTargetChanged(mob, before, after);
        } catch (RuntimeException e) {
            Log.errorRateLimited("event-target", LOG_INTERVAL_MS, "erro no evento entity.target_changed: {}",
                    e.toString());
        }
    }

    /**
     * ServerGamePacketListenerImpl#handleCustomPayload (HEAD) com o payload {@code modbridge:link}.
     * Normalmente na thread de rede: só enfileira para o tick do servidor.
     */
    public static void onRelayPayload(ServerPlayer player, byte[] data) {
        try {
            RelayServer.enqueueInbound(player, data);
        } catch (RuntimeException | LinkageError e) {
            Log.errorRateLimited("relay-inbound", LOG_INTERVAL_MS, "erro recebendo payload do relé: {}", e.toString());
        }
    }

    /** ServerGamePacketListenerImpl#broadcastChatMessage (HEAD). */
    public static void onPlayerChat(ServerPlayer player, String message) {
        if (player == null) {
            return;
        }
        try {
            EntityEvents.onPlayerChat(player, message);
        } catch (RuntimeException e) {
            Log.errorRateLimited("event-chat", LOG_INTERVAL_MS, "erro no evento player.chat: {}", e.toString());
        }
    }
}
