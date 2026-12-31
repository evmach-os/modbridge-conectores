package com.evmach.modbridge.server;

import com.evmach.modbridge.protocol.v1.BlocksResponse;
import com.evmach.modbridge.protocol.v1.CommandReply;
import com.evmach.modbridge.protocol.v1.CommandResult;
import com.evmach.modbridge.protocol.v1.EntityState;
import com.evmach.modbridge.protocol.v1.GetPlayersResponse;
import com.evmach.modbridge.protocol.v1.InventoryState;
import com.evmach.modbridge.protocol.v1.ListCompanionsResponse;
import com.evmach.modbridge.protocol.v1.ListNpcsResponse;
import com.evmach.modbridge.protocol.v1.ObjectsResponse;
import com.evmach.modbridge.protocol.v1.PerceptionReport;
import com.evmach.modbridge.protocol.v1.ResultCode;
import com.evmach.modbridge.protocol.v1.WorldState;

/**
 * Fábrica de {@link CommandResult}. O {@code request_id} é preenchido pelo roteador.
 * Também usado pelo lado cliente (só depende das classes do protocolo).
 */
public final class Results {
    private Results() {
    }

    // ---------------------------------------------------------------- contrato (CONTRACTS.md §10.2)

    public static CommandResult ok(CommandReply reply) {
        return CommandResult.newBuilder()
                .setCode(reply.getCode())
                .setMessage(reply.getMessage())
                .setReply(reply)
                .build();
    }

    public static CommandResult ok(EntityState entity) {
        return CommandResult.newBuilder().setCode(ResultCode.RESULT_CODE_OK).setEntity(entity).build();
    }

    public static CommandResult okPerception(PerceptionReport report) {
        return CommandResult.newBuilder().setCode(ResultCode.RESULT_CODE_OK).setPerception(report).build();
    }

    public static CommandResult okCompanions(ListCompanionsResponse list) {
        return CommandResult.newBuilder().setCode(ResultCode.RESULT_CODE_OK).setCompanions(list).build();
    }

    /** get_inventory (protocolo 1.3): payload {@code inventory}, sem {@code reply}. */
    public static CommandResult okInventory(InventoryState inventory) {
        return CommandResult.newBuilder().setCode(ResultCode.RESULT_CODE_OK).setInventory(inventory).build();
    }

    /** get_blocks (protocolo 1.8): payload {@code blocks}, sem {@code reply}. */
    public static CommandResult okBlocks(BlocksResponse blocks) {
        return CommandResult.newBuilder().setCode(ResultCode.RESULT_CODE_OK).setBlocks(blocks).build();
    }

    /** get_objects (complemento do 1.9): payload {@code objects}, sem {@code reply}. */
    public static CommandResult okObjects(ObjectsResponse objects) {
        return CommandResult.newBuilder().setCode(ResultCode.RESULT_CODE_OK).setObjects(objects).build();
    }

    public static CommandResult error(ResultCode code, String message) {
        return CommandResult.newBuilder()
                .setCode(code)
                .setMessage(message == null ? "" : message)
                .setReply(CommandReply.newBuilder().setCode(code).setMessage(message == null ? "" : message))
                .build();
    }

    // ---------------------------------------------------------------- atalhos do núcleo

    /** CommandReply com código OK, para completar e passar a {@link #ok(CommandReply)}. */
    public static CommandReply.Builder reply() {
        return CommandReply.newBuilder().setCode(ResultCode.RESULT_CODE_OK);
    }

    public static CommandResult ok() {
        return ok(reply().build());
    }

    public static CommandResult ok(String message) {
        return ok(reply().setMessage(message == null ? "" : message).build());
    }

    public static CommandResult okPlayers(GetPlayersResponse players) {
        return CommandResult.newBuilder().setCode(ResultCode.RESULT_CODE_OK).setPlayers(players).build();
    }

    public static CommandResult okNpcs(ListNpcsResponse npcs) {
        return CommandResult.newBuilder().setCode(ResultCode.RESULT_CODE_OK).setNpcs(npcs).build();
    }

    public static CommandResult okWorld(WorldState world) {
        return CommandResult.newBuilder().setCode(ResultCode.RESULT_CODE_OK).setWorld(world).build();
    }

    public static CommandResult notFound(String message) {
        return error(ResultCode.RESULT_CODE_NOT_FOUND, message);
    }

    public static CommandResult invalid(String message) {
        return error(ResultCode.RESULT_CODE_INVALID_ARGUMENT, message);
    }

    public static CommandResult unsupported(String message) {
        return error(ResultCode.RESULT_CODE_UNSUPPORTED, message);
    }

    public static CommandResult unavailable(String message) {
        return error(ResultCode.RESULT_CODE_UNAVAILABLE, message);
    }

    public static CommandResult failure(String message) {
        return error(ResultCode.RESULT_CODE_ERROR, message);
    }

    public static CommandResult timeout(String message) {
        return error(ResultCode.RESULT_CODE_TIMEOUT, message);
    }
}
