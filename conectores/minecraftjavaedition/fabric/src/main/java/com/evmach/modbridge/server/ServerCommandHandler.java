package com.evmach.modbridge.server;

import com.evmach.modbridge.protocol.v1.Command;
import com.evmach.modbridge.protocol.v1.CommandResult;

/** Aplica um comando no servidor, sempre na thread do servidor, durante o tick. */
@FunctionalInterface
public interface ServerCommandHandler {
    /**
     * @return o resultado; o {@code request_id} é preenchido pelo {@link ServerCommandRouter}.
     * @throws Exception qualquer exceção vira {@code RESULT_CODE_ERROR} com a mensagem dela.
     */
    CommandResult handle(net.minecraft.server.MinecraftServer server, Command command) throws Exception;
}
