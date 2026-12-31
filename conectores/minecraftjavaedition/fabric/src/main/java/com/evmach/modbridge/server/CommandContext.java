package com.evmach.modbridge.server;

import java.util.function.Consumer;
import java.util.function.Supplier;

import com.evmach.modbridge.protocol.v1.CommandResult;

import net.minecraft.server.level.ServerPlayer;

/**
 * Contexto do comando em execução no lado servidor (só na thread do servidor), para os handlers que precisam dele
 * (protocolo 1.7, piloto automático):
 * <ul>
 *   <li><b>Quem pediu</b> ({@link #actor()}): o jogador do relé que mandou o comando. null no link servidor, onde "o
 *   jogador" é o principal ({@code PlayerHandlers.mainPlayer}).</li>
 *   <li><b>Resposta adiada</b> ({@link #replier()}): um handler que calcula em pedaços por vários ticks (caminho,
 *   varredura, fundição) devolve {@link #PENDING} e responde depois, dentro do prazo do comando, pelo
 *   {@code replier} (que já preenche o {@code request_id}). Quem chama o roteador ({@code ServerRuntime} e o relé)
 *   não responde nada quando recebe {@link #PENDING}.</li>
 * </ul>
 */
public final class CommandContext {
    /** Marca (comparada por identidade) de "respondo depois": o chamador não responde nada agora. */
    public static final CommandResult PENDING = CommandResult.newBuilder().setMessage("pending").build();

    private static ServerPlayer actor;
    private static Consumer<CommandResult> replier;

    private CommandContext() {
    }

    /**
     * Executa {@code body} com este contexto e restaura o anterior no fim. Argumento null mantém o valor de fora
     * (o relé define a resposta adiada; o RelayGuard, o jogador).
     */
    public static CommandResult run(ServerPlayer actor, Consumer<CommandResult> replier, Supplier<CommandResult> body) {
        ServerPlayer previousActor = CommandContext.actor;
        Consumer<CommandResult> previousReplier = CommandContext.replier;
        if (actor != null) {
            CommandContext.actor = actor;
        }
        if (replier != null) {
            CommandContext.replier = replier;
        }
        try {
            return body.get();
        } finally {
            CommandContext.actor = previousActor;
            CommandContext.replier = previousReplier;
        }
    }

    /** O jogador do relé que mandou o comando em execução; null fora do relé. */
    public static ServerPlayer actor() {
        return actor;
    }

    /**
     * Quem responde depois ao comando em execução (já com o {@code request_id}); null se o caminho do comando não
     * aceita resposta adiada (o handler então responde na hora).
     */
    public static Consumer<CommandResult> replier() {
        return replier;
    }
}
