package com.evmach.modbridge.server;

import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;

import com.evmach.modbridge.core.Log;
import com.evmach.modbridge.protocol.v1.Command;
import com.evmach.modbridge.protocol.v1.CommandResult;
import com.evmach.modbridge.protocol.v1.ResultCode;

import net.minecraft.server.MinecraftServer;

/**
 * Tabela operação -> handler do lado servidor. O núcleo registra os handlers padrão com
 * {@link #registerDefault} (não sobrescreve); a parte features usa {@link #register}.
 */
public final class ServerCommandRouter {
    private static final Map<Command.OpCase, ServerCommandHandler> HANDLERS = new ConcurrentHashMap<>();

    private ServerCommandRouter() {
    }

    /** Registra (ou substitui) o handler de uma operação. Seguro em qualquer thread. */
    public static void register(Command.OpCase op, ServerCommandHandler handler) {
        if (op == null || handler == null || op == Command.OpCase.OP_NOT_SET) {
            throw new IllegalArgumentException("operação/handler inválido: " + op);
        }
        ServerCommandHandler previous = HANDLERS.put(op, handler);
        if (previous != null && previous != handler) {
            Log.debug("handler de {} substituído", op);
        }
    }

    /** Registra um handler só se a operação ainda não tiver um (usado pelos handlers padrão do núcleo). */
    public static void registerDefault(Command.OpCase op, ServerCommandHandler handler) {
        if (op == null || handler == null || op == Command.OpCase.OP_NOT_SET) {
            throw new IllegalArgumentException("operação/handler inválido: " + op);
        }
        HANDLERS.putIfAbsent(op, handler);
    }

    public static boolean isRegistered(Command.OpCase op) {
        return op != null && HANDLERS.containsKey(op);
    }

    /**
     * Aplica um comando (na thread do servidor) e devolve o resultado com o {@code request_id}
     * preenchido. Operação sem handler -> UNSUPPORTED; exceção -> ERROR com a mensagem.
     */
    public static CommandResult dispatch(MinecraftServer server, Command command) {
        Command.OpCase op = command.getOpCase();
        CommandResult result;
        ServerCommandHandler handler = op == null ? null : HANDLERS.get(op);
        if (handler == null) {
            result = Results.error(ResultCode.RESULT_CODE_UNSUPPORTED,
                    "operação não suportada no lado servidor do Minecraft: " + op);
        } else {
            try {
                result = handler.handle(server, command);
                if (result == CommandContext.PENDING) {
                    return result; // resposta adiada (protocolo 1.7): o handler responde depois pelo CommandContext
                }
                if (result == null) {
                    result = Results.error(ResultCode.RESULT_CODE_ERROR, "handler de " + op + " não devolveu resultado");
                }
            } catch (IllegalArgumentException e) {
                result = Results.error(ResultCode.RESULT_CODE_INVALID_ARGUMENT, message(e));
            } catch (Exception e) {
                Log.warn("erro aplicando {} (request {}): {}", op, command.getRequestId(), e.toString());
                result = Results.error(ResultCode.RESULT_CODE_ERROR, message(e));
            } catch (LinkageError e) {
                Log.error("erro de linkagem aplicando {}: {}", op, e.toString());
                result = Results.error(ResultCode.RESULT_CODE_ERROR, message(e));
            }
        }
        return result.toBuilder().setRequestId(command.getRequestId()).build();
    }

    private static String message(Throwable t) {
        String m = t.getMessage();
        return m == null || m.isEmpty() ? t.getClass().getSimpleName() : m;
    }
}
