package com.evmach.modbridge.features.player;

import com.evmach.modbridge.features.util.ProtoValues;
import com.evmach.modbridge.protocol.v1.CommandReply;
import com.evmach.modbridge.protocol.v1.CommandResult;
import com.evmach.modbridge.protocol.v1.Value;
import com.evmach.modbridge.protocol.v1.ValueList;
import com.evmach.modbridge.server.Results;
import java.util.List;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.world.phys.Vec3;

/**
 * Ação {@code path} (protocolo 1.7): a busca do {@link PlayerPathfinder} (a navegação do próprio jogo) em pedaços.
 * Protocolo 1.8: {@code allow_build}/{@code allow_dig} são ignorados — sem caminho a pé, {@code reachable} = false; cavar
 * ou construir o caminho é decisão do host.
 *
 * <p>{@code data}: {@code points} (nós: pés, centro do bloco), {@code reachable}, {@code length} (m),
 * {@code needs_build} (a pé não chega e o alvo está ao alcance da busca), {@code reason} ("", "no_path",
 * "search_limit", "too_far", "no_start"), {@code remaining_m} (do fim ao alvo), {@code end}, {@code partial} (cortado
 * por limite de nós/tempo), {@code nodes_visited}, {@code elapsed_ms}.
 */
final class PlayerTaskServerPath implements PlayerTaskServerJob {
    private final PlayerPathfinder finder;
    private final Vec3 target;
    private final double arrive;

    PlayerTaskServerPath(PlayerPathfinder finder, Vec3 target, double arrive) {
        this.finder = finder;
        this.target = target;
        this.arrive = arrive;
    }

    @Override
    public CommandResult step(ServerPlayer player, long deadlineNanos, boolean last) {
        boolean done = this.finder.step(deadlineNanos);
        if (!done && !last) {
            return null;
        }
        return this.reply(!done);
    }

    @Override
    public void release() {
        this.finder.release();
    }

    private CommandResult reply(boolean timeLimited) {
        PlayerPathfinder.Result r = this.finder.result(timeLimited);
        CommandReply.Builder b = Results.reply()
                .putData("points", points(r.points()))
                .putData("reachable", ProtoValues.bool(r.reachable()))
                .putData("length", ProtoValues.num(round(r.length())))
                .putData("needs_build", ProtoValues.bool(!r.reachable() && !r.tooFar() && !r.noStart()))
                .putData("reason", ProtoValues.str(r.reason()))
                .putData("partial", ProtoValues.bool(r.limited()))
                .putData("nodes_visited", ProtoValues.integer(r.visited()))
                .putData("elapsed_ms", ProtoValues.num(round(r.elapsedMs())))
                .putData("target", ProtoValues.vec3(this.target))
                .putData("arrive_m", ProtoValues.num(this.arrive));
        if (!Double.isNaN(r.remaining())) {
            b.putData("remaining_m", ProtoValues.num(round(r.remaining())));
        }
        if (r.end() != null) {
            b.putData("end", ProtoValues.vec3(Vec3.atBottomCenterOf(r.end())));
        }
        b.setMessage(r.reachable() ? "path found" : "no walking path to the target (" + r.reason() + ")");
        return Results.ok(b.build());
    }

    static Value points(List<Vec3> points) {
        ValueList.Builder list = ValueList.newBuilder();
        for (Vec3 p : points) {
            list.addValues(ProtoValues.vec3(p));
        }
        return Value.newBuilder().setListValue(list).build();
    }

    static double round(double v) {
        return Math.round(v * 100.0) / 100.0;
    }
}
