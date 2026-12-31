package com.evmach.modbridge.features.player;

import com.evmach.modbridge.core.Log;
import com.evmach.modbridge.features.companion.CompanionShared;
import com.evmach.modbridge.features.util.ProtoValues;
import com.evmach.modbridge.protocol.v1.Command;
import com.evmach.modbridge.protocol.v1.CommandResult;
import com.evmach.modbridge.protocol.v1.CompanionCraft;
import com.evmach.modbridge.protocol.v1.PlayerPath;
import com.evmach.modbridge.protocol.v1.PlayerSmelt;
import com.evmach.modbridge.protocol.v1.PlayerTaskRequest;
import com.evmach.modbridge.server.CommandContext;
import com.evmach.modbridge.server.EntityMapper;
import com.evmach.modbridge.server.Results;
import com.evmach.modbridge.server.ServerCommandRouter;
import com.evmach.modbridge.server.WorldObjects;
import com.evmach.modbridge.server.handlers.PlayerHandlers;
import java.util.ArrayList;
import java.util.Collections;
import java.util.Iterator;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.UUID;
import java.util.function.Consumer;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.world.item.Item;
import net.minecraft.world.phys.Vec3;

/**
 * Lado SERVIDOR do piloto automático do protagonista (protocolo 1.7, capacidade {@code player.tasks}): o
 * {@code player_task} com {@code path}, {@code craft}, {@code smelt} e o {@code stop} delas ({@code scan} foi aposentado
 * no protocolo 1.8: procurar é do host, com {@code World.GetBlocks}). O jogador é
 * quem mandou pelo relé ({@link CommandContext#actor()}: no servidor, só o próprio jogador comanda as tarefas dele) ou,
 * no link servidor, o jogador principal. As ações do cliente ({@code walk}, {@code mine_block}, {@code place},
 * {@code eat}, {@code collect}) respondem UNSUPPORTED aqui.
 *
 * <p><b>Nada trava o servidor</b>: {@code path} e o {@code craft} esperando o índice de receitas são
 * consultas ({@link PlayerTaskServerJob}) calculadas em pedaços — o primeiro já no tick do comando, o resto nos ticks
 * seguintes — dentro de ~{@value #TICK_BUDGET_MS} ms por tick SOMANDO todas as consultas (revezando entre elas). A
 * resposta sai quando a consulta termina, por resposta adiada ({@link CommandContext#replier()}), em no máximo
 * ~{@value #REPLY_WINDOW_MS} ms (ou o prazo do comando, se menor): passou disso, sai o que houver, com
 * {@code partial} true. O {@code smelt} é uma ação longa ({@link PlayerTaskServerSmelt}): eventos de andamento, fim
 * por {@code player.task_finished}, resposta no fim ou no prazo do comando.
 */
public final class PlayerTaskServer {
    static final long TICK_BUDGET_MS = 5L;
    private static final long TICK_BUDGET_NANOS = TICK_BUDGET_MS * 1_000_000L;
    /** Mesmo sem orçamento sobrando no tick, uma consulta nova ganha um pedaço mínimo (e a resposta pode sair já). */
    private static final long MIN_SLICE_NANOS = 500_000L;
    /** Prazo das respostas adiadas (o prazo padrão de um comando no bridge é 2 s). */
    static final long REPLY_WINDOW_MS = 1_800L;
    /** Folga entre o prazo da resposta e o prazo do comando (fila do link, rede, relé). */
    private static final long REPLY_MARGIN_MS = 300L;
    /** O smelt responde até isto antes do prazo do comando (o fim, depois disso, vem pelo evento). */
    private static final long SMELT_REPLY_MARGIN_MS = 1_500L;
    private static final long DEFAULT_TIMEOUT_MS = 2_000L;
    /** Servidor integrado pausado: nada roda no mundo, a consulta pode ir até isto de uma vez. */
    private static final long PAUSED_BUDGET_NANOS = 50_000_000L;
    /** Consultas em andamento por jogador, no máximo. */
    static final int MAX_PENDING_PER_PLAYER = 4;

    /** Consulta esperando a resposta. */
    private record Pending(UUID player, String action, PlayerTaskServerJob job, Consumer<CommandResult> replier,
                           long replyDeadlineNanos) {
    }

    private static final List<Pending> PENDING = new ArrayList<>();
    private static final Map<UUID, PlayerTaskServerSmelt> SMELTS = new LinkedHashMap<>();
    private static int budgetTick = Integer.MIN_VALUE;
    private static long budgetStart;
    private static long budgetSpent;

    private PlayerTaskServer() {
    }

    /** Registra o handler do {@code player_task} no roteador do lado servidor. */
    public static void register() {
        ServerCommandRouter.register(Command.OpCase.PLAYER_TASK, PlayerTaskServer::handle);
    }

    /** A cada tick do servidor (pelo {@code Features}): consultas em pedaços e fundições. */
    public static void tick(MinecraftServer server) {
        tickQueries(server);
        tickSmelts(server);
    }

    /** Servidor integrado pausado: as respostas adiadas não podem esperar o fim da pausa (a fornalha, sim). */
    public static void tickPaused(MinecraftServer server) {
        tickQueries(server);
    }

    /** O servidor parou: solta tudo (sem resposta: o link está fechando). */
    public static void clear() {
        for (Pending p : PENDING) {
            safeRelease(p.job());
        }
        PENDING.clear();
        SMELTS.clear();
        budgetTick = Integer.MIN_VALUE;
        budgetSpent = 0L;
    }

    // ================================================================== comando

    static CommandResult handle(MinecraftServer server, Command command) {
        PlayerTaskRequest req = command.getPlayerTask();
        PlayerTaskRequest.ActionCase action = req.getActionCase();
        switch (action) {
            case WALK, MINE_BLOCK, PLACE, EAT, COLLECT, ACTIVATE -> {
                return Results.unsupported("player_task." + action.name().toLowerCase(Locale.ROOT)
                        + " é do lado cliente (player.autopilot)");
            }
            case ACTION_NOT_SET -> {
                return Results.invalid("player_task sem ação (path, craft, smelt, stop)");
            }
            case SCAN -> {
                return Results.unsupported("ação aposentada no protocolo 1.8: use World.GetBlocks e a busca do host "
                        + "(ModBridge.Sdk.Voxels)");
            }
            default -> {
            }
        }
        ServerPlayer player = CommandContext.actor();
        if (player == null) {
            player = PlayerHandlers.mainPlayer(server);
        }
        if (player == null) {
            return Results.notFound("nenhum jogador conectado");
        }
        if (action == PlayerTaskRequest.ActionCase.STOP) {
            return stop(server, player);
        }
        if (!player.isAlive() || player.isRemoved()) {
            return Results.unavailable("o jogador não está vivo");
        }
        long timeoutMs = command.getTimeoutMs() > 0L ? command.getTimeoutMs() : DEFAULT_TIMEOUT_MS;
        return switch (action) {
            case PATH -> path(server, player, req.getPath(), timeoutMs);
            case CRAFT -> craft(server, player, req.getCraft(), timeoutMs);
            case SMELT -> smelt(player, req.getSmelt(), timeoutMs);
            default -> Results.invalid("ação desconhecida: " + action);
        };
    }

    private static CommandResult path(MinecraftServer server, ServerPlayer player, PlayerPath req, long timeoutMs) {
        if (!req.hasTarget()) {
            return Results.invalid("path.target é obrigatório");
        }
        Vec3 target = EntityMapper.toVec3(req.getTarget());
        if (!Double.isFinite(target.x) || !Double.isFinite(target.y) || !Double.isFinite(target.z)) {
            return Results.invalid("path.target com valores não finitos");
        }
        if (!Double.isFinite(req.getArriveM()) || req.getArriveM() < 0.0) {
            return Results.invalid("path.arrive_m deve ser >= 0");
        }
        CommandResult busy = busy(player);
        if (busy != null) {
            return busy;
        }
        double arrive = req.getArriveM() > 0.0 ? req.getArriveM() : PlayerPathfinder.DEFAULT_ARRIVE;
        ServerLevel level = player.level();
        PlayerPathfinder finder = PlayerPathfinder.start(level, player, target, arrive);
        if (finder == null) {
            return Results.unavailable("o tipo modbridge:companion (a sonda do caminho) não está registrado");
        }
        // Protocolo 1.8: allow_build/allow_dig são ignorados (caminho que cava ou constrói é decisão do host).
        return run(server, player, "path", new PlayerTaskServerPath(finder, target, arrive), timeoutMs);
    }

    private static CommandResult craft(MinecraftServer server, ServerPlayer player, CompanionCraft req, long timeoutMs) {
        Item item = CompanionShared.item(req.getItem());
        if (item == null) {
            return Results.invalid("craft.item: unknown item '" + req.getItem() + "'");
        }
        if (player.isSpectator()) {
            return Results.unavailable("o jogador está no modo espectador");
        }
        CommandResult busy = busy(player);
        if (busy != null) {
            return busy;
        }
        int count = req.getCount() <= 0 ? 1 : Math.min(req.getCount(), PlayerTaskServerCraft.MAX_COUNT);
        if (!WorldObjects.craftStationOk(player.level(), req.getStation())) {
            // Complemento do 1.9: só a mesa de trabalho fabrica; outra estação → success = false, no_station.
            return Results.ok(Results.reply()
                    .setMessage("no_station")
                    .putData("action", ProtoValues.str("craft"))
                    .putData("success", ProtoValues.bool(false))
                    .putData("reason", ProtoValues.str("no_station"))
                    .putData("station", ProtoValues.str(req.getStation().trim()))
                    .putData("crafted", ProtoValues.str(""))
                    .putData("count", ProtoValues.integer(0))
                    .putData("missing", ProtoValues.strList(List.of()))
                    .build());
        }
        return run(server, player, "craft", new PlayerTaskServerCraft(player.level(), item, count), timeoutMs);
    }

    private static CommandResult smelt(ServerPlayer player, PlayerSmelt req, long timeoutMs) {
        if (req.getItem().isBlank()) {
            return Results.invalid("smelt.item é obrigatório (ex.: raw_iron)");
        }
        if (player.isSpectator()) {
            return Results.unavailable("o jogador está no modo espectador");
        }
        PlayerTaskServerSmelt running = SMELTS.get(player.getUUID());
        if (running != null && !running.finished()) {
            return Results.unavailable("já há uma fundição em andamento (o stop cancela)");
        }
        PlayerTaskServerSmelt.Start start = PlayerTaskServerSmelt.start(player.level(), player, req.getItem(),
                req.getCount());
        if (start.reply() != null) {
            return start.reply();
        }
        PlayerTaskServerSmelt task = start.task();
        SMELTS.put(player.getUUID(), task);
        Consumer<CommandResult> later = CommandContext.replier();
        long window = timeoutMs - SMELT_REPLY_MARGIN_MS;
        if (later == null || window <= 0L) {
            return task.acceptedReply();
        }
        task.replyLater(later, System.nanoTime() + window * 1_000_000L);
        return CommandContext.PENDING;
    }

    /** Stop: cancela as consultas em andamento (respondem "cancelado") e a fundição do jogador. */
    private static CommandResult stop(MinecraftServer server, ServerPlayer player) {
        List<String> cancelled = new ArrayList<>();
        Iterator<Pending> it = PENDING.iterator();
        while (it.hasNext()) {
            Pending p = it.next();
            if (!p.player().equals(player.getUUID())) {
                continue;
            }
            it.remove();
            safeRelease(p.job());
            safeReply(p.replier(), Results.unavailable("cancelled: player_task.stop"));
            cancelled.add(p.action());
        }
        PlayerTaskServerSmelt smelt = SMELTS.remove(player.getUUID());
        if (smelt != null && !smelt.finished()) {
            smelt.cancel(server, "stopped");
            cancelled.add("smelt");
        }
        return Results.ok(Results.reply()
                .setMessage(cancelled.isEmpty() ? "nothing to stop on the server" : "stopped")
                .putData("side", ProtoValues.str("server"))
                .putData("stopped", ProtoValues.bool(!cancelled.isEmpty()))
                .putData("cancelled", ProtoValues.strList(cancelled))
                .build());
    }

    // ================================================================== consultas em pedaços

    /** Mais consultas do jogador em andamento do que o limite: recusa (UNAVAILABLE). */
    private static CommandResult busy(ServerPlayer player) {
        int n = 0;
        for (Pending p : PENDING) {
            if (p.player().equals(player.getUUID())) {
                n++;
            }
        }
        return n >= MAX_PENDING_PER_PLAYER
                ? Results.unavailable("consultas demais em andamento para este jogador (máx. " + MAX_PENDING_PER_PLAYER + ")")
                : null;
    }

    /**
     * Primeiro pedaço já no tick do comando; terminou, responde na hora. Senão fica pendente e responde depois
     * (resposta adiada), no máximo até o prazo. Sem resposta adiada neste caminho (ou pausado), responde já com o que
     * tiver.
     */
    private static CommandResult run(MinecraftServer server, ServerPlayer player, String action, PlayerTaskServerJob job,
                                     long timeoutMs) {
        boolean paused = server.isPaused();
        long slice = paused ? PAUSED_BUDGET_NANOS : Math.max(MIN_SLICE_NANOS, budgetLeft(server));
        CommandResult r = step(job, player, slice, false);
        if (r != null) {
            safeRelease(job);
            return r;
        }
        Consumer<CommandResult> later = CommandContext.replier();
        if (later == null || paused) {
            r = step(job, player, 0L, true);
            safeRelease(job);
            return r;
        }
        long window = Math.min(REPLY_WINDOW_MS, Math.max(100L, timeoutMs - REPLY_MARGIN_MS));
        PENDING.add(new Pending(player.getUUID(), action, job, later, System.nanoTime() + window * 1_000_000L));
        return CommandContext.PENDING;
    }

    private static void tickQueries(MinecraftServer server) {
        if (PENDING.isEmpty()) {
            return;
        }
        // Reveza: quem foi primeiro neste tick vai por último no próximo.
        Collections.rotate(PENDING, -1);
        Iterator<Pending> it = PENDING.iterator();
        while (it.hasNext()) {
            Pending p = it.next();
            ServerPlayer player = server.getPlayerList().getPlayer(p.player());
            CommandResult r;
            if (player == null || player.hasDisconnected()) {
                r = Results.unavailable("o jogador saiu");
            } else {
                boolean last = System.nanoTime() >= p.replyDeadlineNanos();
                long left = budgetLeft(server);
                if (!last && left <= 0L) {
                    continue; // sem orçamento neste tick: continua no próximo (o prazo garante a resposta)
                }
                r = step(p.job(), player, Math.max(0L, left), last);
            }
            if (r != null) {
                it.remove();
                safeRelease(p.job());
                safeReply(p.replier(), r);
            }
        }
    }

    /** Um pedaço de até {@code sliceNanos}, contado no orçamento do tick; erro vira ERROR (e termina). */
    private static CommandResult step(PlayerTaskServerJob job, ServerPlayer player, long sliceNanos, boolean last) {
        long t0 = System.nanoTime();
        try {
            return job.step(player, t0 + sliceNanos, last);
        } catch (RuntimeException | LinkageError e) {
            Log.warnRateLimited("player-task-job", 10_000L, "piloto automático: erro numa consulta: {}", e.toString());
            return Results.failure("erro no servidor: " + e);
        } finally {
            budgetSpent += System.nanoTime() - t0;
        }
    }

    /** Orçamento que sobra neste tick (zera a cada tick do servidor, ou a cada 50 ms com o integrado pausado). */
    private static long budgetLeft(MinecraftServer server) {
        int t = server.getTickCount();
        long now = System.nanoTime();
        if (t != budgetTick || now - budgetStart > 50_000_000L) {
            budgetTick = t;
            budgetStart = now;
            budgetSpent = 0L;
        }
        return TICK_BUDGET_NANOS - budgetSpent;
    }

    private static void tickSmelts(MinecraftServer server) {
        if (SMELTS.isEmpty()) {
            return;
        }
        Iterator<PlayerTaskServerSmelt> it = SMELTS.values().iterator();
        while (it.hasNext()) {
            PlayerTaskServerSmelt s = it.next();
            boolean done;
            try {
                done = s.tick(server);
            } catch (RuntimeException | LinkageError e) {
                Log.warnRateLimited("player-task-smelt", 10_000L, "piloto automático: erro na fundição: {}", e.toString());
                s.cancel(server, "error");
                done = true;
            }
            if (done) {
                it.remove();
            }
        }
    }

    private static void safeRelease(PlayerTaskServerJob job) {
        try {
            job.release();
        } catch (RuntimeException e) {
            Log.warnRateLimited("player-task-release", 10_000L, "piloto automático: erro soltando consulta: {}",
                    e.toString());
        }
    }

    private static void safeReply(Consumer<CommandResult> replier, CommandResult result) {
        try {
            replier.accept(result);
        } catch (RuntimeException e) {
            Log.warnRateLimited("player-task-reply", 10_000L, "piloto automático: erro respondendo: {}", e.toString());
        }
    }
}
