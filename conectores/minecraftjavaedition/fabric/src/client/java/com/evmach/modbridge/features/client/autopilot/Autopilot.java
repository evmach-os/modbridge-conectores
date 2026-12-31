package com.evmach.modbridge.features.client.autopilot;

import java.util.ArrayList;
import java.util.Iterator;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.concurrent.TimeUnit;

import com.evmach.modbridge.client.ClientRuntime;
import com.evmach.modbridge.client.PlayerController;
import com.evmach.modbridge.client.relay.ClientRelay;
import com.evmach.modbridge.core.Log;
import com.evmach.modbridge.core.Values;
import com.evmach.modbridge.link.GameLinkConnection;
import com.evmach.modbridge.protocol.v1.Capability;
import com.evmach.modbridge.protocol.v1.Command;
import com.evmach.modbridge.protocol.v1.CommandReply;
import com.evmach.modbridge.protocol.v1.CommandResult;
import com.evmach.modbridge.protocol.v1.PlayerActivate;
import com.evmach.modbridge.protocol.v1.PlayerCollect;
import com.evmach.modbridge.protocol.v1.PlayerEat;
import com.evmach.modbridge.protocol.v1.PlayerMineBlock;
import com.evmach.modbridge.protocol.v1.PlayerPlace;
import com.evmach.modbridge.protocol.v1.PlayerTaskRequest;
import com.evmach.modbridge.protocol.v1.PlayerWalk;
import com.evmach.modbridge.protocol.v1.ResultCode;
import com.evmach.modbridge.protocol.v1.Value;
import com.evmach.modbridge.server.Results;

import net.minecraft.client.Minecraft;
import net.minecraft.client.player.LocalPlayer;
import net.minecraft.core.BlockPos;
import net.minecraft.world.phys.Vec3;

/**
 * Piloto automático do protagonista, lado cliente (protocolo 1.7, capacidade {@code player.autopilot}): as ações
 * {@code walk}, {@code mine_block}, {@code place}, {@code eat}, {@code collect}, {@code activate} (protocolo 1.9) e o
 * {@code stop} do
 * {@code PlayerTaskRequest}, dirigindo o jogador com as teclas e a mira (como uma pessoa), nunca mexendo no mundo por
 * fora. Uma ação por vez: uma nova interrompe a anterior ({@code reason = "interrupted"}, {@code interrupted_by}); o
 * {@code stop} termina a atual com {@code reason = "stopped"}.
 *
 * <p>As ações longas ({@code walk}, {@code mine_block}, {@code collect}, {@code eat}, {@code activate}) respondem na hora
 * ({@code accepted}/{@code started}; recusada na hora → {@code false} e {@code reason}) e sempre terminam com o evento
 * {@code player.task_finished} ({@code action}, {@code success}, {@code reason}, {@code request_id} e os dados da
 * ação); o andamento vai em {@code player.task_progress}. O {@code place} é curto e responde o comando no fim.
 * Terminam também com: {@code screen_open} (tela aberta: inventário, chat, pausa), {@code died},
 * {@code player_changed} (troca de dimensão), {@code left_world}, {@code link_lost} (bridge fora por 2 s),
 * {@code error}. Ao terminar, solta todas as teclas e a câmera.
 *
 * <p>Ganchos (via {@code ClientRuntime}/{@code ClientHooks}): {@link #handle} (comando), {@link #onClientTick}
 * (começo do {@code Minecraft#tick}), {@link #onInputTick} (depois de {@code ClientInput#tick}), {@link #onFrame}
 * (fim de {@code MouseHandler#handleAccumulatedMovement}) e {@link #ownsAttack} (mixin do
 * {@code Minecraft#continueAttack}). Tudo na thread do cliente.
 */
public final class Autopilot {
    public static final String CAPABILITY = "player.autopilot";
    /** Ações do lado cliente (params["actions"] da capacidade). */
    public static final String ACTIONS = "walk,mine_block,place,eat,collect,activate,stop";

    private static final int MAX_POINTS = 4096;
    /** Bridge fora por isto (ticks) → a ação termina ({@code link_lost}): ninguém mais acompanha. */
    private static final int LINK_LOST_TICKS = 40;
    /** Prazo do place: o timeout do comando menos esta folga (ms), entre 500 ms e 3 s. */
    private static final long PLACE_MARGIN_MS = 250L;
    private static final int MAX_PLACED = 512;

    private static final Pilot PILOT = new Pilot();
    /** Posições que o próprio piloto colocou nesta sessão (pode quebrar de volta: mesa, tocha, torre). */
    private static final LinkedHashSet<Long> PLACED = new LinkedHashSet<>();

    private static AutopilotTask current;
    private static LocalPlayer taskPlayer;
    private static GameLinkConnection replyLink;
    private static GameLinkConnection.Received replyTo;
    private static int linkDownTicks;
    /** Último quadro que avançou a mira; sem quadros há {@link #FRAMELESS_NANOS}, o tick avança. */
    private static long lastFrameNanos;
    private static final long FRAMELESS_NANOS = TimeUnit.MILLISECONDS.toNanos(100L);

    private Autopilot() {
    }

    // ---------------------------------------------------------------- roteamento

    /**
     * true para um {@code player_task} do lado cliente (walk, mine_block, place, eat, collect, activate, stop; sem ação também,
     * para responder INVALID_ARGUMENT aqui). path/craft/smelt/scan são do servidor (no relé, repassados).
     */
    public static boolean isClientTask(Command command) {
        if (command.getOpCase() != Command.OpCase.PLAYER_TASK) {
            return false;
        }
        return switch (command.getPlayerTask().getActionCase()) {
            case WALK, MINE_BLOCK, PLACE, EAT, COLLECT, ACTIVATE, STOP, ACTION_NOT_SET -> true;
            default -> false;
        };
    }

    /**
     * Aplica um {@code player_task} do lado cliente. Devolve null quando a resposta vai depois: {@code place} (no
     * fim) e {@code stop} no relé (o servidor remoto responde, depois de o cliente já ter soltado tudo).
     */
    public static CommandResult handle(Minecraft minecraft, GameLinkConnection link,
            GameLinkConnection.Received received) {
        LocalPlayer player = minecraft.player;
        if (player == null || minecraft.level == null) {
            return Results.unavailable("nenhum jogador local num mundo");
        }
        PILOT.refresh(minecraft);
        Command command = received.command();
        PlayerTaskRequest req = command.getPlayerTask();
        long requestId = command.getRequestId();
        AutopilotTask task;
        switch (req.getActionCase()) {
            case STOP:
                return stop(minecraft, link, received);
            case WALK: {
                PlayerWalk walk = req.getWalk();
                if (walk.getPointsCount() == 0) {
                    return Results.invalid("walk exige ao menos um ponto em points");
                }
                if (walk.getPointsCount() > MAX_POINTS) {
                    return Results.invalid("walk aceita no máximo " + MAX_POINTS + " pontos");
                }
                List<Vec3> points = new ArrayList<>(walk.getPointsCount());
                for (com.evmach.modbridge.protocol.v1.Vec3 p : walk.getPointsList()) {
                    if (!finite(p)) {
                        return Results.invalid("walk: ponto inválido (NaN/infinito)");
                    }
                    points.add(footPoint(p));
                }
                if (!Double.isFinite(walk.getArriveM()) || walk.getArriveM() < 0.0) {
                    return Results.invalid("walk: arrive_m inválido");
                }
                task = new WalkTask(requestId, points, walk.getArriveM(), walk.getSprint());
                break;
            }
            case MINE_BLOCK: {
                PlayerMineBlock mine = req.getMineBlock();
                if (!mine.hasPosition() || !finite(mine.getPosition())) {
                    return Results.invalid("mine_block exige position");
                }
                task = new MineBlockTask(requestId, blockPos(mine.getPosition()), mine.getCollect());
                break;
            }
            case PLACE: {
                PlayerPlace place = req.getPlace();
                if (!place.hasPosition() || !finite(place.getPosition())) {
                    return Results.invalid("place exige position");
                }
                String badFace = PlaceTask.validateFace(place.getFace());
                if (badFace != null) {
                    return Results.invalid(badFace);
                }
                task = new PlaceTask(requestId, blockPos(place.getPosition()), place.getBlock(), place.getFace(),
                        placeDeadline(received));
                break;
            }
            case EAT: {
                PlayerEat eat = req.getEat();
                task = new EatTask(requestId, eat.getItem());
                break;
            }
            case COLLECT: {
                PlayerCollect collect = req.getCollect();
                if (!Double.isFinite(collect.getRadiusM()) || collect.getRadiusM() < 0.0) {
                    return Results.invalid("collect: radius_m inválido");
                }
                task = new CollectTask(requestId, collect.getRadiusM());
                break;
            }
            case ACTIVATE: {
                // Protocolo 1.9: mira e clique direito (entity_id, senão position, senão o que está na mira).
                PlayerActivate activate = req.getActivate();
                if (activate.hasPosition() && !finite(activate.getPosition())) {
                    return Results.invalid("activate: position inválida (NaN/infinito)");
                }
                task = new ActivateTask(requestId, activate.getEntityId(),
                        activate.hasPosition() ? blockPos(activate.getPosition()) : null);
                break;
            }
            case ACTION_NOT_SET:
                return Results.invalid("player_task exige uma ação");
            default:
                return Results.unsupported("ação do servidor no lado cliente: " + req.getActionCase());
        }
        if (player.isSpectator()) {
            return Results.failure("o jogador está no modo espectador");
        }
        // Uma ação por vez: a nova interrompe a anterior.
        interrupt(minecraft, task.action);
        PILOT.resetProgress();
        AutopilotTask.Outcome refused;
        if (minecraft.gui.screen() != null) {
            refused = AutopilotTask.Outcome.fail("screen_open");
        } else {
            try {
                refused = task.begin(PILOT);
            } catch (RuntimeException | LinkageError e) {
                Log.errorRateLimited("autopilot-begin", 10_000L, "piloto automático: erro começando {}: {}",
                        task.action, e.toString());
                refused = AutopilotTask.Outcome.fail("error").with("error", Values.of(e.toString()));
            }
        }
        if (refused != null) {
            safeRelease(task);
            PILOT.aim.clear();
            Map<String, Value> data = endData(task, refused);
            if (task.repliesAtEnd()) {
                return failureResult(task.action, refused.reason(), data);
            }
            PilotEvents.queue(minecraft, PilotEvents.TASK_FINISHED, data); // sai depois desta resposta
            return Results.ok(Results.reply()
                    .setMessage(task.action + " recusado: " + describe(refused.reason()))
                    .putData("action", Values.of(task.action))
                    .putData("accepted", Values.of(false))
                    .putData("started", Values.of(false))
                    .putData("reason", Values.of(refused.reason()))
                    .build());
        }
        current = task;
        taskPlayer = player;
        linkDownTicks = 0;
        PILOT.controls.engage();
        Log.debug("piloto automático: {} começou (request {})", task.action, requestId);
        if (task.repliesAtEnd()) {
            replyLink = link;
            replyTo = received;
            return null;
        }
        CommandReply.Builder reply = Results.reply()
                .setMessage(task.action + " começou")
                .putData("action", Values.of(task.action))
                .putData("accepted", Values.of(true))
                .putData("started", Values.of(true));
        Map<String, Value> start = new LinkedHashMap<>();
        task.describeStart(start);
        reply.putAllData(start);
        return Results.ok(reply.build());
    }

    /**
     * {@code stop}: interrompe a ação atual e solta tudo — as teclas e a câmera do piloto e também o que o
     * {@code PlayerController} segurava ({@code set_movement}, {@code use_item} com {@code hold_ms}, o giro do
     * {@code look}) e uma quebra em andamento. No relé (servidor remoto com ModBridge que concedeu
     * {@code player.tasks}) o bridge só fala com este link: o pedido segue também para o servidor, que responde.
     */
    private static CommandResult stop(Minecraft minecraft, GameLinkConnection link,
            GameLinkConnection.Received received) {
        String stopped = current == null ? "" : current.action;
        interrupt(minecraft, "stop");
        PILOT.controls.release(minecraft);
        PILOT.aim.clear();
        PlayerController.releaseInputs(minecraft);
        if (minecraft.gameMode != null && minecraft.gameMode.isDestroying()) {
            minecraft.gameMode.stopDestroyBlock();
        }
        if (ClientRelay.isActive() && relayGrantsTasks()) {
            CommandResult forwarded = ClientRelay.forward(minecraft, link, received);
            if (forwarded == null) {
                return null; // o servidor responde com o request_id original
            }
            Log.debug("piloto automático: stop não chegou ao servidor do relé: {}", forwarded.getMessage());
        }
        return Results.ok(Results.reply()
                .setMessage(stopped.isEmpty() ? "nada em andamento; teclas soltas" : stopped + " interrompido")
                .putData("stopped", Values.of(stopped))
                .putData("autopilot_action", Values.of(stopped))
                .putData("keys_released", Values.of(true))
                .build());
    }

    private static boolean relayGrantsTasks() {
        for (Capability c : ClientRelay.currentCapabilities()) {
            if ("player.tasks".equals(c.getName())) {
                return true;
            }
        }
        return false;
    }

    // ---------------------------------------------------------------- ticks

    /**
     * Começo do {@code Minecraft#tick} (depois dos comandos do tick): confere jogador/tela/link, avança a ação e manda
     * os eventos enfileirados (inclusive o fim de uma ação recusada na hora, depois da resposta dela).
     */
    public static void onClientTick(Minecraft minecraft) {
        AutopilotTask task = current;
        if (task != null) {
            PILOT.refresh(minecraft);
            String abort = abortReason(minecraft);
            if (abort != null) {
                finish(minecraft, task, AutopilotTask.Outcome.fail(abort));
            } else if (task.deadlineNanos() != 0L && System.nanoTime() - task.deadlineNanos() > 0L) {
                finish(minecraft, task, AutopilotTask.Outcome.fail("timeout"));
            } else {
                PILOT.controls.tick(minecraft);
                AutopilotTask.Outcome outcome;
                try {
                    outcome = task.tick(PILOT);
                } catch (RuntimeException | LinkageError e) {
                    Log.errorRateLimited("autopilot-tick", 10_000L, "piloto automático: erro em {}: {}", task.action,
                            e.toString());
                    outcome = AutopilotTask.Outcome.fail("error").with("error", Values.of(e.toString()));
                }
                if (outcome != null) {
                    finish(minecraft, task, outcome);
                } else if (minecraft.player != null && System.nanoTime() - lastFrameNanos > FRAMELESS_NANOS) {
                    // Janela sem quadros (minimizada): o tick leva a mira. Com quadros, só eles (sem tremer entre a
                    // posição do tick e a interpolada do quadro).
                    PILOT.aim.advance(minecraft.player, 1.0F);
                }
            }
        }
        PilotEvents.flush(minecraft);
    }

    /** Logo depois de {@code ClientInput#tick}: as teclas do piloto substituem as do teclado (e do set_movement). */
    public static void onInputTick(LocalPlayer player) {
        if (current != null && player == taskPlayer) {
            PILOT.controls.applyTo(player);
        }
    }

    /** Todo quadro, depois do mouse e da mira do {@code look}: avança a mira do piloto (prevalece). */
    public static void onFrame(Minecraft minecraft) {
        if (current == null) {
            return;
        }
        lastFrameNanos = System.nanoTime();
        LocalPlayer player = minecraft.player;
        if (PILOT.aim.active() && player != null && player == taskPlayer) {
            PILOT.aim.advance(player, minecraft.getDeltaTracker().getGameTimeDeltaPartialTick(true));
        }
    }

    /**
     * true enquanto o {@code mine_block} segura o ataque: o {@code Minecraft#continueAttack} do vanilla não roda (ele
     * cancelaria a quebra com a janela sem foco ou o botão solto).
     */
    public static boolean ownsAttack() {
        AutopilotTask task = current;
        return task != null && task.ownsAttack();
    }

    /** true com uma ação em andamento. */
    public static boolean isActive() {
        return current != null;
    }

    /** Saída do mundo / link parado: termina a ação, solta tudo e esquece os blocos colocados. */
    public static void reset(Minecraft minecraft, String reason) {
        AutopilotTask task = current;
        if (task != null) {
            PILOT.refresh(minecraft);
            finish(minecraft, task, AutopilotTask.Outcome.fail(reason));
        }
        PILOT.controls.release(minecraft);
        PILOT.aim.clear();
        PLACED.clear();
        BuildingBlocks.clearCache();
        PilotEvents.flush(minecraft); // o fim ainda sai se o link estiver de pé; senão é descartado
    }

    // ---------------------------------------------------------------- blocos do próprio piloto

    static boolean placedByPilot(BlockPos pos) {
        return PLACED.contains(pos.asLong());
    }

    static void rememberPlaced(BlockPos pos) {
        long key = pos.asLong();
        PLACED.remove(key);
        PLACED.add(key);
        if (PLACED.size() > MAX_PLACED) {
            Iterator<Long> it = PLACED.iterator();
            it.next();
            it.remove();
        }
    }

    // ---------------------------------------------------------------- fim

    private static String abortReason(Minecraft minecraft) {
        LocalPlayer player = minecraft.player;
        if (player == null || minecraft.level == null) {
            return "left_world";
        }
        if (player != taskPlayer) {
            return taskPlayer != null && taskPlayer.isDeadOrDying() ? "died" : "player_changed";
        }
        if (player.isDeadOrDying()) {
            return "died";
        }
        if (minecraft.gui.screen() != null) {
            return "screen_open";
        }
        GameLinkConnection link = ClientRuntime.link();
        if (link == null || !link.isConnected()) {
            if (++linkDownTicks > LINK_LOST_TICKS) {
                return "link_lost";
            }
        } else {
            linkDownTicks = 0;
        }
        return null;
    }

    /** Termina a ação atual: {@code stopped} pelo stop; {@code interrupted} (com {@code interrupted_by}) por outra. */
    private static void interrupt(Minecraft minecraft, String by) {
        AutopilotTask task = current;
        if (task != null) {
            finish(minecraft, task, "stop".equals(by)
                    ? AutopilotTask.Outcome.fail("stopped")
                    : AutopilotTask.Outcome.fail("interrupted").with("interrupted_by", Values.of(by)));
        }
    }

    /** Fim da ação: solta teclas, câmera e o que for dela; evento {@code player.task_finished} (ou a resposta do place). */
    private static void finish(Minecraft minecraft, AutopilotTask task, AutopilotTask.Outcome outcome) {
        if (current != task) {
            return;
        }
        current = null;
        taskPlayer = null;
        PILOT.controls.release(minecraft);
        PILOT.aim.clear();
        safeRelease(task);
        Map<String, Value> data = endData(task, outcome);
        Log.debug("piloto automático: {} terminou (sucesso {}, motivo '{}')", task.action, outcome.success(),
                outcome.reason());
        if (task.repliesAtEnd()) {
            GameLinkConnection link = replyLink;
            GameLinkConnection.Received received = replyTo;
            replyLink = null;
            replyTo = null;
            if (link != null && received != null) {
                CommandResult result = outcome.success()
                        ? Results.ok(Results.reply().setMessage(task.action + " concluído").putAllData(data).build())
                        : failureResult(task.action, outcome.reason(), data);
                link.reply(received, result.toBuilder().setRequestId(received.command().getRequestId()).build());
            }
            return;
        }
        PilotEvents.queue(minecraft, PilotEvents.TASK_FINISHED, data);
    }

    private static void safeRelease(AutopilotTask task) {
        try {
            task.release(PILOT);
        } catch (RuntimeException | LinkageError e) {
            Log.errorRateLimited("autopilot-release", 10_000L, "piloto automático: erro soltando {}: {}", task.action,
                    e.toString());
        }
    }

    /** {@code action}, {@code success}, {@code reason}, {@code request_id}, os dados do resultado e os da ação. */
    private static Map<String, Value> endData(AutopilotTask task, AutopilotTask.Outcome outcome) {
        Map<String, Value> data = new LinkedHashMap<>();
        data.put("action", Values.of(task.action));
        data.put("success", Values.of(outcome.success()));
        if (!outcome.reason().isEmpty()) {
            data.put("reason", Values.of(outcome.reason()));
        }
        data.put("request_id", Values.of(task.requestId));
        data.put("duration_ms", Values.of(task.elapsedMs()));
        data.putAll(outcome.data());
        Map<String, Value> extra = new LinkedHashMap<>();
        try {
            task.describeEnd(PILOT, extra);
        } catch (RuntimeException | LinkageError e) {
            Log.debug("piloto automático: erro descrevendo o fim de {}: {}", task.action, e.toString());
        }
        for (Map.Entry<String, Value> e : extra.entrySet()) {
            data.putIfAbsent(e.getKey(), e.getValue());
        }
        return data;
    }

    /**
     * Resultado de erro do {@code place} com o motivo e os dados na {@code reply}. Código como o SDK espera: sem o item
     * → NOT_FOUND; lugar ocupado, sem apoio, fora do alcance ou sem vista → INVALID_ARGUMENT; o resto → ERROR.
     */
    private static CommandResult failureResult(String action, String reason, Map<String, Value> data) {
        String message = action + ": " + describe(reason);
        ResultCode code = switch (reason) {
            case "no_item", "unknown_item" -> ResultCode.RESULT_CODE_NOT_FOUND;
            case "occupied", "occupied_by_player", "no_support", "too_far", "obstructed", "not_a_block" ->
                    ResultCode.RESULT_CODE_INVALID_ARGUMENT;
            default -> ResultCode.RESULT_CODE_ERROR;
        };
        CommandReply reply = CommandReply.newBuilder()
                .setCode(code)
                .setMessage(message)
                .putAllData(data)
                .build();
        return CommandResult.newBuilder()
                .setCode(code)
                .setMessage(message)
                .setReply(reply)
                .build();
    }

    /** Texto curto (pt-BR) de um motivo, para a mensagem. */
    static String describe(String reason) {
        return switch (reason) {
            case "screen_open" -> "há uma tela aberta (inventário, chat, pausa)";
            case "too_far" -> "o bloco está fora do alcance (4,5 m)";
            case "protected" -> "bloco de construção: o piloto não quebra";
            case "obstructed" -> "nada à vista para mirar (outro bloco no caminho)";
            case "missing_tool" -> "o bloco exige uma ferramenta que o jogador não tem";
            case "no_free_hand" -> "a barra só tem armas";
            case "no_block" -> "não há bloco nessa posição";
            case "not_mineable" -> "líquido não se quebra";
            case "unbreakable" -> "bloco inquebrável";
            case "restricted" -> "o modo de jogo/proteção não deixa quebrar aqui";
            case "no_item" -> "o jogador não tem esse item";
            case "unknown_item" -> "item desconhecido";
            case "not_a_block" -> "o item na mão não é um bloco";
            case "occupied" -> "a posição já tem um bloco";
            case "occupied_by_player" -> "a posição está ocupada pelo jogador";
            case "no_support" -> "nenhum bloco de apoio para essa face";
            case "no_food" -> "sem comida no inventário";
            case "not_hungry" -> "o jogador não está com fome";
            case "cannot_eat" -> "o jogo não deixou comer";
            case "cannot_select" -> "não deu para pôr o item na barra";
            case "rejected" -> "o jogo/servidor recusou";
            case "stuck" -> "travou (sem avançar por ~3 s)";
            case "unsafe" -> "perigo no caminho (lava ou queda)";
            case "timeout" -> "passou do tempo";
            case "interrupted" -> "interrompido por outra ação";
            case "stopped" -> "parado pelo stop";
            case "nothing_found" -> "nenhum item no chão no raio";
            case "unreachable" -> "não deu para chegar aos itens";
            case "inventory_full" -> "o inventário está cheio";
            case "not_loaded" -> "posição fora dos chunks carregados";
            case "not_found" -> "nada para ativar (alvo não encontrado ou nada na mira)";
            case "locked" -> "trancado (só abre com redstone)";
            default -> reason;
        };
    }

    // ---------------------------------------------------------------- utilitários

    private static boolean finite(com.evmach.modbridge.protocol.v1.Vec3 v) {
        return Double.isFinite(v.getX()) && Double.isFinite(v.getY()) && Double.isFinite(v.getZ());
    }

    /**
     * Ponto do walk: x e z inteiros são coordenadas de bloco (o canto) → vai para o centro do bloco (+0,5), onde o
     * jogador cabe sem raspar nas quinas; o resto fica como veio (o {@code path} do servidor já manda os centros).
     */
    private static Vec3 footPoint(com.evmach.modbridge.protocol.v1.Vec3 p) {
        double x = p.getX();
        double z = p.getZ();
        if (x == Math.rint(x) && z == Math.rint(z)) {
            x += 0.5;
            z += 0.5;
        }
        return new Vec3(x, p.getY(), z);
    }

    private static BlockPos blockPos(com.evmach.modbridge.protocol.v1.Vec3 v) {
        return BlockPos.containing(v.getX(), v.getY(), v.getZ());
    }

    /** Prazo do place: o timeout do comando (padrão 2 s) menos a folga, entre 500 ms e 3 s. */
    private static long placeDeadline(GameLinkConnection.Received received) {
        long timeoutMs = received.command().getTimeoutMs() > 0L ? received.command().getTimeoutMs() : 2000L;
        long budget = Math.max(500L, Math.min(3000L, timeoutMs - PLACE_MARGIN_MS));
        return received.receivedNanos() + TimeUnit.MILLISECONDS.toNanos(budget);
    }
}
