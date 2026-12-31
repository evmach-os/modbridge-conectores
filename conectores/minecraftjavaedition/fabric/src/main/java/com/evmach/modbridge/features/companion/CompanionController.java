package com.evmach.modbridge.features.companion;

import com.evmach.modbridge.features.util.ProtoValues;
import com.evmach.modbridge.protocol.v1.Event;
import com.evmach.modbridge.protocol.v1.Value;
import com.evmach.modbridge.server.EntityMapper;
import com.evmach.modbridge.server.ServerEvents;
import java.util.ArrayList;
import java.util.Iterator;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import net.minecraft.core.BlockPos;
import net.minecraft.network.chat.Component;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.tags.FluidTags;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.util.Mth;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.LivingEntity;
import net.minecraft.world.entity.ai.navigation.PathNavigation;
import net.minecraft.world.entity.item.ItemEntity;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.item.BlockItem;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.level.pathfinder.Path;
import net.minecraft.world.phys.AABB;
import net.minecraft.world.phys.Vec3;

/**
 * Executa, a cada tick do servidor, a ação atual pedida pela API para um companheiro.
 *
 * <p>Ações principais (exclusivas): move_to, follow, attack, pick_up, give e as ações longas ({@link CompanionTask}:
 * craft e place do protocolo 1.6; as primitivas break_block e walk do protocolo 1.8; interact do protocolo 1.9) e o
 * wait (protocolo 1.9: parado, ou passeando num raio com sandbox, até outra ordem). Uma nova ação principal
 * interrompe a anterior (evento {@code companion.action_finished} com success=false, reason "interrupted"). say,
 * look_at e play_animation não cancelam a ação principal. O follow usa só a navegação do jogo (protocolo 1.8: sem
 * construir nem cavar caminho — isso é decisão do host); longe demais e sem progresso, teleporta para perto do alvo.
 * stop cancela tudo. Desligado ({@link CompanionEntity#isPoweredOff()}), a ação em andamento termina com
 * reason "shutdown" e ele não faz mais nada. Parado ou seguindo, ele pega sozinho os itens que um jogador
 * jogou (Q) perto dele ({@code companion.item_received}) e recolhe os blocos temporários (place com
 * pick_up_after). Todo método público roda na thread do servidor.
 */
public final class CompanionController {
    public enum Action { IDLE, MOVE_TO, FOLLOW, ATTACK, PICK_UP, GIVE, CRAFT, PLACE, BREAK_BLOCK, WALK, WAIT, INTERACT }

    /** Distância em que ele para ao seguir (sem valor no pedido): fica a ~4,5–7 blocos, sem colar no dono. */
    public static final double DEFAULT_FOLLOW_MIN = 4.5;
    /** Histerese do seguir: parado, só volta a andar quando o alvo passa de min + isto (evita recalcular a cada passo). */
    public static final double FOLLOW_RESUME_EXTRA = 2.5;
    /**
     * Seguir teleporta para perto do alvo a mais disto dele (ou do {@code max_distance_m} do pedido, se maior; um valor
     * menor vira este), como os pets do jogo.
     */
    public static final double FOLLOW_TELEPORT_DISTANCE = 64.0;
    /** {@code max_distance_m} padrão do follow (os scripts mandam 64): o próprio piso do teleporte. */
    public static final double DEFAULT_FOLLOW_MAX = FOLLOW_TELEPORT_DISTANCE;
    /** Seguir e atacar: a mais disto do alvo, corre (o passo normal é mais lento que o jogador andando). */
    private static final double RUN_DISTANCE = 8.0;
    /** Velocidade correndo (~7,5 m/s; o jogador correndo faz 5,6). */
    private static final double RUN_SPEED = 1.4;
    /** Seguir: recalcula o caminho no máximo a cada isto (ticks); o alvo andou 2 blocos ou o caminho acabou. */
    private static final int FOLLOW_REPATH = 10;
    /** Seguir: recalcula mesmo com o caminho em andamento a cada isto (ticks). */
    private static final int FOLLOW_REPATH_MAX = 40;
    /** Teleporte com o alvo no ar: procura o chão até isto abaixo dele (blocos). */
    private static final int TELEPORT_DROP = 32;
    public static final double DEFAULT_PICKUP_RADIUS = 8.0;
    public static final double MAX_PICKUP_RADIUS = 32.0;
    public static final double DEFAULT_SAY_RADIUS = 32.0;

    private static final int MOVE_TIMEOUT = 20 * 60;
    private static final int TASK_TIMEOUT = 20 * 45;
    private static final int LOOK_TIMEOUT = 60;
    private static final int ATTACK_COOLDOWN = 20;
    private static final double MOVE_STOP_DISTANCE = 1.0;
    private static final double PICKUP_REACH = 1.5;
    private static final double GIVE_DISTANCE = 2.5;
    private static final double IDLE_LOOK_AT_OWNER = 8.0;
    /** Itens jogados por jogadores a até esta distância (m) são pegos sozinhos (parado ou seguindo). */
    private static final double THROWN_PICKUP_RADIUS = 3.0;
    private static final int THROWN_SCAN_INTERVAL = 5;
    /** wait com sandbox: pausa entre um passeio e outro (ticks, mínimo + aleatório até o dobro). */
    private static final int WAIT_WANDER_PAUSE = 20 * 4;
    /** wait: velocidade do passeio (multiplicador da navegação). */
    private static final double WAIT_WANDER_SPEED = 0.6;
    /** wait: mais longe que isto do ponto (m), volta para ele (empurrado, ou a caminho da position). */
    private static final double WAIT_RETURN_DISTANCE = 1.5;

    private final CompanionEntity mob;

    private int thrownScanCooldown;

    // craft, place (protocolo 1.6); break_block, walk (protocolo 1.8)
    private CompanionTask task;
    /** Blocos colocados com pick_up_after: recolhidos depois (craft que os usa, ou ao se afastar/1 min). */
    private final List<Temporary> temporaries = new ArrayList<>();
    private int temporaryScanCooldown;

    private record Temporary(BlockPos pos, Item item, long placedAt) {
    }

    /** Recolhe o bloco temporário quando ele se afasta mais que isto (se ainda estiver a até 8 blocos). */
    private static final double TEMPORARY_LEAVE_DISTANCE = 5.0;
    private static final int TEMPORARY_MAX_AGE = 20 * 60;

    // ação principal
    private Action action = Action.IDLE;
    private String actionName = "";
    private long actionStart;
    private long actionDeadline;
    private double speed = 1.0;
    private Vec3 targetPos;
    private Entity targetEntity;
    private ItemEntity targetItem;
    private double minDistance;
    /** Seguir: andando até o alvo (true) ou parado esperando ele se afastar além de min + FOLLOW_RESUME_EXTRA. */
    private boolean followMoving;
    /** Seguir: onde ele estava na última vez que chegou 1 bloco mais perto do alvo, e quando. */
    private int followRepathAge;
    private Vec3 followAim;
    private double maxDistance;
    private Item wantedItem;
    private boolean searchMode;
    private double radius;
    private int count;
    /** give: soltar no pé do alvo (true) ou pôr no inventário dele (false). */
    private boolean giveDrop;
    private int repathCooldown;
    private int attackCooldown;
    private int failures;
    private int hits;
    // wait (protocolo 1.9)
    private Vec3 waitAnchor;
    private boolean waitSandbox;
    private double waitRadius;
    private long waitNextWanderAt;

    // look_at
    private Vec3 lookPos;
    private Entity lookEntity;
    private boolean lookPending;
    private long lookStart;

    // animações: a "do usuário" (play_animation) e a "automática" (ataque, pegar, entregar, falar)
    private String userAnim = "";
    private int userMode;
    private long userStart;
    private long userEndAt = -1L;
    private long userFinishAt = -1L;
    private boolean userFinishPending;
    private String autoAnim = "";
    private int autoMode;
    private int autoDuration;
    private long autoStart;
    private long autoEnd;
    private String appliedKey = "";

    CompanionController(CompanionEntity mob) {
        this.mob = mob;
    }

    // ================================================================== API (comandos)

    public void moveTo(Vec3 pos, double speed) {
        this.begin(Action.MOVE_TO, "move_to", MOVE_TIMEOUT);
        this.targetPos = pos;
        this.speed = speed;
        this.mob.getNavigation().moveTo(pos.x, pos.y, pos.z, speed);
        this.repathCooldown = 20;
    }

    /**
     * Segue o alvo com a navegação do jogo (protocolo 1.8: nada de construir/cavar caminho): para a
     * {@code minDistance} (histerese de {@link #FOLLOW_RESUME_EXTRA}) e corre quando fica para trás. A mais de
     * {@code max(64, maxDistance)} blocos, teleporta ({@code maxDistance} abaixo de 64 vira 64) — já na ordem, porque
     * longe assim a área dele pode estar carregada sem rodar os ticks.
     */
    public void follow(Entity target, double minDistance, double maxDistance, double speed) {
        this.begin(Action.FOLLOW, "follow", Integer.MAX_VALUE / 2);
        this.targetEntity = target;
        this.minDistance = minDistance;
        this.maxDistance = Math.max(FOLLOW_TELEPORT_DISTANCE, maxDistance);
        this.speed = speed;
        this.followMoving = true;
        this.resetFollow();
        if (this.mob.level() instanceof ServerLevel level && target.level() == level) {
            this.catchUp(level, target);
        }
    }

    /** Longe demais do alvo do seguir: teleporta para perto dele. Falso = perto, ou sem lugar firme em volta (tenta de novo). */
    private boolean catchUp(ServerLevel level, Entity target) {
        double d = this.mob.distanceTo(target);
        if (d <= this.maxDistance || !this.teleportNear(level, target)) {
            return false;
        }
        String who = target == this.mob.getOwner() ? "você" : "o alvo";
        this.followProgress("teleporte", "Fiquei a " + (int) d + " blocos: teleportando para perto de " + who);
        this.resetFollow();
        return true;
    }

    /** A velocidade para alcançar algo a {@code distance}: longe, corre (nunca mais devagar que a pedida). */
    private double chaseSpeed(double distance) {
        return distance > RUN_DISTANCE ? Math.max(this.speed, RUN_SPEED) : this.speed;
    }

    private void resetFollow() {
        this.followRepathAge = FOLLOW_REPATH_MAX;
        this.followAim = null;
        this.repathCooldown = 0;
    }

    /**
     * Protocolo 1.9: espera até outra ordem. {@code position} null = onde está; senão anda até lá e espera. Sem
     * sandbox fica parado (olhando o dono, pegando o que jogarem); com sandbox passeia a esmo a até {@code radius} m
     * do ponto. Termina só com outra ordem (action_finished "wait" com interrupted/stopped).
     */
    public void waitHere(Vec3 position, boolean sandbox, double radius) {
        this.begin(Action.WAIT, "wait", Integer.MAX_VALUE / 2);
        this.waitAnchor = position != null ? position : this.mob.position();
        this.waitSandbox = sandbox;
        this.waitRadius = radius;
        this.waitNextWanderAt = this.now() + WAIT_WANDER_PAUSE;
        this.mob.setTarget(null);
        if (position != null) {
            this.mob.getNavigation().moveTo(position.x, position.y, position.z, 1.0);
        } else {
            this.mob.getNavigation().stop();
        }
    }

    /**
     * Protocolo 1.9: distância do dono além da qual sai o {@code companion.lost}: {@code max(64, max_distance_m)} do
     * follow em andamento, senão 64.
     */
    double lostDistance() {
        return this.action == Action.FOLLOW ? this.maxDistance : FOLLOW_TELEPORT_DISTANCE;
    }

    public void attack(LivingEntity target) {
        this.begin(Action.ATTACK, "attack", TASK_TIMEOUT * 2);
        this.targetEntity = target;
        this.speed = 1.2;
        this.attackCooldown = 0;
        this.mob.equipBestWeapon();
        this.mob.setTarget(target);
    }

    /**
     * Começa uma ação longa (craft, place; protocolo 1.8: break_block, walk) como ação principal; o fim vem pelo
     * {@code companion.action_finished} com {@code action = task.action()}.
     */
    void startTask(Action kind, CompanionTask next) {
        this.begin(kind, next.action(), next.timeoutTicks());
        this.task = next;
        this.mob.setTarget(null);
    }

    /**
     * Encerra a ação principal em andamento (se houver) com o motivo dado, sem o evento do {@code stop}
     * (ex.: "shutdown"). Para a navegação.
     */
    public void interruptMain(String reason) {
        if (this.action != Action.IDLE) {
            this.finishMain(false, reason, null);
        }
        this.mob.getNavigation().stop();
    }

    /** Lembra um bloco colocado com pick_up_after (place). */
    void rememberTemporary(BlockPos pos, Item item, long now) {
        this.temporaries.removeIf(t -> t.pos().equals(pos));
        this.temporaries.add(new Temporary(pos.immutable(), item, now));
    }

    /** O bloco em pos era temporário: deixa de ser (quem chamou o recolhe). true se era. */
    boolean takeTemporary(BlockPos pos) {
        return this.temporaries.removeIf(t -> t.pos().equals(pos));
    }

    /** Recebeu um item de alguém (clique): só a animação de pegar. */
    void onItemReceived() {
        this.playAuto("pickup", CompanionEntity.MODE_ONCE, 0);
    }

    public void pickUp(ItemEntity item) {
        this.begin(Action.PICK_UP, "pick_up", TASK_TIMEOUT);
        this.targetItem = item;
        this.searchMode = false;
    }

    public void pickUpNearest(Item item, double radius) {
        this.begin(Action.PICK_UP, "pick_up", TASK_TIMEOUT);
        this.wantedItem = item;
        this.radius = radius;
        this.searchMode = true;
        this.targetItem = null;
    }

    public void give(Entity target, Item item, int count) {
        this.give(target, item, count, false);
    }

    /** {@code drop} (protocolo 1.8): solta no pé do alvo em vez de pôr no inventário dele. */
    public void give(Entity target, Item item, int count, boolean drop) {
        this.begin(Action.GIVE, "give", TASK_TIMEOUT);
        this.targetEntity = target;
        this.wantedItem = item;
        this.count = count;
        this.giveDrop = drop;
    }

    /** Fala no chat para jogadores próximos ("&lt;Nome&gt; texto"). Devolve quantos receberam. */
    public int say(ServerLevel level, String text, double radius) {
        String name = this.mob.getName().getString();
        Component message = Component.literal("<" + name + "> " + text);
        double r = radius > 0.0 ? radius : DEFAULT_SAY_RADIUS;
        int recipients = 0;
        for (ServerPlayer player : level.players()) {
            if (player.distanceToSqr(this.mob) <= r * r) {
                player.sendSystemMessage(message);
                recipients++;
            }
        }
        int ticks = Math.max(20, Math.min(100, 16 + text.length() * 2));
        this.playAuto("talk", CompanionEntity.MODE_LOOP, ticks);
        Map<String, Value> data = new LinkedHashMap<>();
        data.put("recipients", ProtoValues.integer(recipients));
        CompanionEvents.actionFinished(this.mob, "say", true, "", data);
        return recipients;
    }

    public void lookAt(Vec3 pos) {
        this.cancelLook("interrupted");
        this.lookPos = pos;
        this.lookEntity = null;
        this.lookPending = true;
        this.lookStart = this.now();
    }

    public void lookAt(Entity entity) {
        this.cancelLook("interrupted");
        this.lookPos = null;
        this.lookEntity = entity;
        this.lookPending = true;
        this.lookStart = this.now();
    }

    /**
     * Toca uma animação. loop=true força repetição; senão usa o modo natural ("hold" fica parado na
     * pose final, o resto toca uma vez). durationMs > 0 limita a duração. Nome vazio/"none" para.
     */
    public void playAnimation(String name, boolean loop, long durationMs) {
        if (this.userFinishPending) {
            this.userFinishPending = false;
            this.finishedEvent("play_animation", false, "interrupted", animData(this.userAnim));
        }
        long now = this.now();
        CompanionAnimationSpecs.Spec spec = CompanionAnimationSpecs.get(name);
        if (name == null || name.isEmpty() || spec == null) {
            this.userAnim = "";
            this.userEndAt = -1L;
            this.finishedEvent("play_animation", true, "", animData(""));
            return;
        }
        int mode = loop ? CompanionEntity.MODE_LOOP
                : (spec.loopMode() == CompanionAnimationSpecs.LoopMode.HOLD ? CompanionEntity.MODE_HOLD : CompanionEntity.MODE_ONCE);
        int durationTicks = durationMs > 0L ? (int) Math.max(1L, Math.min(Integer.MAX_VALUE / 2, durationMs / 50L)) : 0;
        this.userAnim = name;
        this.userMode = mode;
        this.userStart = now;
        if (mode == CompanionEntity.MODE_ONCE) {
            this.userEndAt = now + (durationTicks > 0 ? durationTicks : spec.lengthTicks());
        } else {
            this.userEndAt = durationTicks > 0 ? now + durationTicks : -1L;
        }
        this.userFinishAt = now + (durationTicks > 0 ? durationTicks : spec.lengthTicks());
        this.userFinishPending = true;
    }

    /** Para tudo: ação principal, olhar, animações e navegação. */
    public void stop() {
        if (this.action != Action.IDLE) {
            // As ações longas terminam com "interrupted" (lista de motivos do protocolo 1.4); as outras, "stopped".
            this.finishMain(false, this.task != null ? "interrupted" : "stopped", null);
        }
        this.cancelLook("stopped");
        if (this.userFinishPending) {
            this.userFinishPending = false;
            this.finishedEvent("play_animation", false, "stopped", animData(this.userAnim));
        }
        this.userAnim = "";
        this.userEndAt = -1L;
        this.autoAnim = "";
        this.mob.getNavigation().stop();
        this.mob.setTarget(null);
        this.finishedEvent("stop", true, "", null);
    }

    /** Nome da ação em andamento ("idle" se nenhuma). */
    public String currentAction() {
        if (this.action != Action.IDLE) {
            return this.actionName;
        }
        return this.lookPending ? "look_at" : "idle";
    }

    /** Animação pedida pelo usuário em andamento ("" se nenhuma). */
    public String userAnimation() {
        return this.userAnim;
    }

    // ================================================================== tick

    void tick(ServerLevel level) {
        long now = level.getGameTime();
        if (this.mob.isPoweredOff()) {
            // Protocolo 1.6: desligado (ou inicializando) não faz nada; a ação em andamento termina com "shutdown".
            if (this.action != Action.IDLE) {
                this.finishMain(false, "shutdown", null);
            }
            this.cancelLook("shutdown");
            this.mob.setTarget(null);
            this.mob.getNavigation().stop();
            return;
        }
        switch (this.action) {
            case MOVE_TO -> this.tickMoveTo(now);
            case FOLLOW -> this.tickFollow(level);
            case ATTACK -> this.tickAttack(level, now);
            case PICK_UP -> this.tickPickUp(level, now);
            case GIVE -> this.tickGive(level, now);
            case CRAFT, PLACE, BREAK_BLOCK, WALK, INTERACT -> this.tickTask(level, now);
            case WAIT -> this.tickWait(level, now);
            case IDLE -> this.tickIdle();
        }
        if (this.action != Action.PICK_UP && this.action != Action.GIVE) {
            this.tickGroundItems(level); // também trabalhando ou lutando, como um jogador
        }
        if (this.action == Action.IDLE || this.action == Action.FOLLOW || this.action == Action.WAIT) {
            this.tickTemporaries(level, now);
        }
        this.tickLook(now);
        this.tickAnimations(now);
    }

    /** Um passo da ação longa (até o prazo dela). */
    private void tickTask(ServerLevel level, long now) {
        CompanionTask t = this.task;
        if (t == null) {
            this.finishMain(false, "interrupted", null);
            return;
        }
        if (now > this.actionDeadline) {
            this.finishMain(false, "timeout", null);
            return;
        }
        CompanionTask.Result out = t.tick(level, now);
        if (out != null && this.task == t) {
            this.finishMain(out.success(), out.reason(), out.extra());
        }
    }

    /**
     * Blocos temporários (place com pick_up_after) que nenhum craft recolheu: quando ele se afasta (ou depois de
     * 1 min), recolhe na hora se ainda estiver a até 8 blocos; mais longe, esquece (o bloco fica).
     */
    private void tickTemporaries(ServerLevel level, long now) {
        if (this.temporaries.isEmpty() || --this.temporaryScanCooldown > 0) {
            return;
        }
        this.temporaryScanCooldown = 10;
        Iterator<Temporary> it = this.temporaries.iterator();
        while (it.hasNext()) {
            Temporary t = it.next();
            double d = this.mob.position().distanceTo(Vec3.atCenterOf(t.pos()));
            boolean due = d > TEMPORARY_LEAVE_DISTANCE || now - t.placedAt() > TEMPORARY_MAX_AGE;
            if (!due) {
                continue;
            }
            it.remove();
            if (d > 8.0 || !(t.item() instanceof BlockItem bi) || !level.getBlockState(t.pos()).is(bi.getBlock())
                    || PlacedBlocks.isPlayerPlaced(level, t.pos())) {
                continue; // longe, trocado ou o jogador pôs um igual no lugar: fica
            }
            level.destroyBlock(t.pos(), false, this.mob);
            CompanionWork.store(level, this.mob, new ItemStack(t.item()));
            this.playAuto("pickup", CompanionEntity.MODE_ONCE, 0);
        }
    }

    /**
     * Itens no chão, depois do atraso de coleta: os jogados (Q) por qualquer jogador a até 3 m e, como um jogador, tudo em
     * que ele encosta (1 bloco) — o que um monstro soltou, o que caiu de um bloco. Pega e equipa sozinho. Nunca pega o que
     * ele mesmo soltou/entregou. Um item que não cabe não impede os outros.
     */
    private void tickGroundItems(ServerLevel level) {
        if (--this.thrownScanCooldown > 0) {
            return;
        }
        this.thrownScanCooldown = THROWN_SCAN_INTERVAL;
        if (!this.mob.isAlive()) {
            return;
        }
        AABB touch = this.mob.getBoundingBox().inflate(1.0, 0.5, 1.0);
        AABB box = this.mob.getBoundingBox().inflate(THROWN_PICKUP_RADIUS, 2.0, THROWN_PICKUP_RADIUS);
        List<ItemEntity> items = level.getEntitiesOfClass(ItemEntity.class, box,
                e -> e.isAlive() && !e.getItem().isEmpty() && !e.hasPickUpDelay() && e.getOwner() != this.mob
                        && (e.getOwner() instanceof Player
                                ? e.distanceToSqr(this.mob) <= THROWN_PICKUP_RADIUS * THROWN_PICKUP_RADIUS
                                : e.getBoundingBox().intersects(touch)));
        boolean any = false;
        for (ItemEntity e : items) {
            Entity thrower = e.getOwner();
            ItemStack stack = e.getItem();
            String id = CompanionEvents.itemId(stack);
            CompanionEntity.Stored stored = this.mob.receiveItem(stack);
            if (stored.count() <= 0) {
                continue; // sem espaço para este: fica no chão
            }
            any = true;
            this.mob.take(e, stored.count());
            if (stored.remainder().isEmpty()) {
                e.discard();
            } else {
                e.setItem(stored.remainder().copy());
            }
            if (thrower instanceof Player) {
                CompanionEvents.itemReceived(this.mob, thrower, id, stored.count(), CompanionEvents.SOURCE_THROWN,
                        stored.slot(), stored.equipped());
            }
        }
        if (any && this.action != Action.ATTACK) {
            this.playAuto("pickup", CompanionEntity.MODE_ONCE, 0);
        }
    }

    /**
     * wait (protocolo 1.9): parado no ponto (volta se foi empurrado para longe) ou, com sandbox, um passeio curto para
     * um ponto aleatório no raio a cada poucos segundos.
     */
    private void tickWait(ServerLevel level, long now) {
        PathNavigation nav = this.mob.getNavigation();
        Vec3 anchor = this.waitAnchor;
        double fromAnchor = Math.sqrt(horizontalSqr(this.mob.position(), anchor));
        double limit = this.waitSandbox ? this.waitRadius + WAIT_RETURN_DISTANCE : WAIT_RETURN_DISTANCE;
        if (fromAnchor > limit) {
            if (nav.isDone() && --this.repathCooldown <= 0) {
                nav.moveTo(anchor.x, anchor.y, anchor.z, 1.0);
                this.repathCooldown = 20;
            }
            return;
        }
        if (!this.waitSandbox) {
            if (!nav.isDone() && fromAnchor <= 0.5) {
                nav.stop();
            }
            if (nav.isDone()) {
                this.tickIdle();
            }
            return;
        }
        if (!nav.isDone() || now < this.waitNextWanderAt) {
            if (nav.isDone()) {
                this.tickIdle();
            }
            return;
        }
        this.waitNextWanderAt = now + WAIT_WANDER_PAUSE + this.mob.getRandom().nextInt(WAIT_WANDER_PAUSE);
        BlockPos spot = this.wanderSpot(level, anchor, this.waitRadius);
        if (spot != null) {
            nav.moveTo(spot.getX() + 0.5, spot.getY(), spot.getZ() + 0.5, WAIT_WANDER_SPEED);
        }
    }

    /** Um ponto em que ele fica em pé (chão firme, 2 blocos livres, sem líquido) a até {@code radius} do âncora. */
    private BlockPos wanderSpot(ServerLevel level, Vec3 anchor, double radius) {
        for (int attempt = 0; attempt < 10; attempt++) {
            double ang = this.mob.getRandom().nextDouble() * Math.PI * 2.0;
            double dist = Math.sqrt(this.mob.getRandom().nextDouble()) * radius;
            BlockPos column = BlockPos.containing(anchor.x + Math.cos(ang) * dist, anchor.y, anchor.z + Math.sin(ang) * dist);
            for (int dy = 2; dy >= -3; dy--) {
                BlockPos feet = column.above(dy);
                if (!level.hasChunkAt(feet)) {
                    break;
                }
                BlockPos below = feet.below();
                if (level.getBlockState(below).getCollisionShape(level, below).isEmpty()) {
                    continue;
                }
                if (!level.getBlockState(feet).getCollisionShape(level, feet).isEmpty()
                        || !level.getBlockState(feet.above()).getCollisionShape(level, feet.above()).isEmpty()
                        || !level.getFluidState(feet).isEmpty()) {
                    continue;
                }
                return feet.immutable();
            }
        }
        return null;
    }

    private static double horizontalSqr(Vec3 a, Vec3 b) {
        double dx = a.x - b.x;
        double dz = a.z - b.z;
        return dx * dx + dz * dz;
    }

    private void tickIdle() {
        if (this.lookPos != null || this.lookEntity != null || !this.userAnim.isEmpty()) {
            return;
        }
        Entity owner = this.mob.getOwner();
        if (owner != null && owner.level() == this.mob.level() && this.mob.distanceToSqr(owner) < IDLE_LOOK_AT_OWNER * IDLE_LOOK_AT_OWNER) {
            this.mob.getLookControl().setLookAt(owner, 10.0F, (float) this.mob.getMaxHeadXRot());
        }
    }

    private void tickMoveTo(long now) {
        Vec3 p = this.targetPos;
        double dx = p.x - this.mob.getX();
        double dz = p.z - this.mob.getZ();
        double horizontal = Math.sqrt(dx * dx + dz * dz);
        double dy = Math.abs(p.y - this.mob.getY());
        if (horizontal <= MOVE_STOP_DISTANCE && dy < 1.5) {
            Map<String, Value> data = new LinkedHashMap<>();
            data.put("distance", ProtoValues.num(horizontal));
            this.finishMain(true, "", data);
            return;
        }
        if (now > this.actionDeadline) {
            this.finishMain(false, "timeout", null);
            return;
        }
        PathNavigation nav = this.mob.getNavigation();
        if (this.repathCooldown > 0) {
            this.repathCooldown--;
        }
        if (this.repathCooldown <= 0 && (nav.isDone() || nav.isStuck())) {
            this.failures++;
            if (this.failures > 4) {
                this.finishMain(false, "unreachable", null);
                return;
            }
            nav.moveTo(p.x, p.y, p.z, this.speed);
            this.repathCooldown = 20;
        }
    }

    private void tickFollow(ServerLevel level) {
        Entity t = this.targetEntity;
        if (!valid(t) || t.level() != this.mob.level()) {
            this.finishMain(false, "target_lost", null);
            return;
        }
        this.mob.getLookControl().setLookAt(t, 10.0F, (float) this.mob.getMaxHeadXRot());
        double d = this.mob.distanceTo(t);
        Vec3 g = t.position();
        if (this.catchUp(level, t)) {
            return;
        }
        // Histerese: andando, para ao chegar a minDistance; parado, só volta a andar quando o alvo passa de
        // minDistance + FOLLOW_RESUME_EXTRA. Se o dono chega perto, ele não se afasta nem recalcula o caminho.
        if (this.followMoving && d <= this.minDistance) {
            this.followMoving = false;
            this.mob.getNavigation().stop();
            this.resetFollow();
            return;
        }
        if (!this.followMoving) {
            if (d <= this.minDistance + FOLLOW_RESUME_EXTRA) {
                this.resetFollow(); // parado não conta como "sem progresso"
                return;
            }
            this.followMoving = true;
            this.resetFollow();
        }
        PathNavigation nav = this.mob.getNavigation();
        nav.setSpeedModifier(this.chaseSpeed(d)); // muda de passo no meio do caminho
        this.followRepathAge++;
        if (--this.repathCooldown > 0) {
            return;
        }
        boolean moved = this.followAim == null || this.followAim.distanceToSqr(g) > 4.0;
        if (!moved && !nav.isDone() && !nav.isStuck() && this.followRepathAge < FOLLOW_REPATH_MAX) {
            return;
        }
        // O navegador do jogo só planeja no chão, na água ou montado (no ar, espera).
        if (!this.mob.onGround() && !this.mob.isInLiquid() && !this.mob.isPassenger()) {
            return;
        }
        this.repathCooldown = FOLLOW_REPATH;
        this.followRepathAge = 0;
        double far = this.mob.position().distanceTo(g);
        boolean segment = far > CompanionWalker.MAX_SEGMENT;
        Vec3 aim = segment ? CompanionWalker.waypointToward(level, this.mob.position(), g, CompanionWalker.MAX_SEGMENT * 0.8)
                : g;
        BlockPos aimPos = BlockPos.containing(aim);
        Path path = level.hasChunkAt(aimPos)
                ? CompanionWalker.findPath(this.mob, aimPos, segment ? 1 : Math.max(0, (int) Math.floor(this.minDistance) - 1))
                : null;
        if (path == null || !CompanionWalker.worthWalking(path, this.mob.position(), aim)) {
            // Sem caminho andando (parede, buraco): espera parado, sem pular na parede. O host percebe e vem cavando.
            this.repathCooldown = FOLLOW_REPATH_MAX;
            return;
        }
        this.followAim = g;
        nav.moveTo(path, this.chaseSpeed(d));
    }

    /** {@code companion.task_progress} do seguir ({@code action} "follow"), para os scripts narrarem. */
    private void followProgress(String step, String detail) {
        Event.Builder e = Event.newBuilder()
                .setType(CompanionTask.TASK_PROGRESS)
                .setTimestampMs(System.currentTimeMillis())
                .setSource(EntityMapper.ref(this.mob))
                .putData("action", ProtoValues.str("follow"))
                .putData("step", ProtoValues.str(step))
                .putData("detail", ProtoValues.str(detail));
        ServerEvents.emit(e);
    }

    private void tickAttack(ServerLevel level, long now) {
        if (!(this.targetEntity instanceof LivingEntity t)) {
            this.finishMain(false, "target_lost", null);
            return;
        }
        if (t.isDeadOrDying() || t.getRemovalReason() == Entity.RemovalReason.KILLED) {
            this.finishMain(true, "target_dead", this.hitsData());
            return;
        }
        if (!valid(t) || t.level() != this.mob.level()) {
            this.finishMain(false, "target_lost", this.hitsData());
            return;
        }
        if (now > this.actionDeadline) {
            this.finishMain(false, "timeout", this.hitsData());
            return;
        }
        if (this.mob.getTarget() != t) {
            this.mob.setTarget(t);
        }
        this.mob.getLookControl().setLookAt(t, 30.0F, 30.0F);
        if (this.attackCooldown > 0) {
            this.attackCooldown--;
        }
        PathNavigation nav = this.mob.getNavigation();
        if (this.mob.isWithinMeleeAttackRange(t) && this.mob.hasLineOfSight(t)) {
            if (this.attackCooldown <= 0) {
                this.attackCooldown = ATTACK_COOLDOWN;
                this.playAuto("attack", CompanionEntity.MODE_ONCE, 0);
                if (this.mob.doHurtTarget(level, t)) {
                    this.hits++;
                }
            }
        } else if (--this.repathCooldown <= 0) {
            nav.moveTo(t, this.chaseSpeed(this.mob.distanceTo(t)));
            this.repathCooldown = 8;
        }
    }

    private void tickPickUp(ServerLevel level, long now) {
        if (now > this.actionDeadline) {
            this.finishMain(false, "timeout", null);
            return;
        }
        ItemEntity it = this.targetItem;
        if (it == null || !it.isAlive() || it.getItem().isEmpty()) {
            it = this.searchMode ? this.findNearestItem(level) : null;
            this.targetItem = it;
            this.repathCooldown = 0;
            if (it == null) {
                this.finishMain(false, this.searchMode ? "no_item_in_radius" : "item_gone", null);
                return;
            }
        }
        this.mob.getLookControl().setLookAt(it.getX(), it.getY(), it.getZ());
        double dx = it.getX() - this.mob.getX();
        double dz = it.getZ() - this.mob.getZ();
        double horizontal = Math.sqrt(dx * dx + dz * dz);
        double dy = Math.abs(it.getY() - this.mob.getY());
        if (horizontal <= PICKUP_REACH && dy <= 1.5) {
            this.mob.getNavigation().stop();
            if (it.hasPickUpDelay()) {
                return;
            }
            ItemStack stack = it.getItem();
            String id = CompanionEvents.itemId(stack);
            CompanionEntity.Stored stored = this.mob.receiveItem(stack);
            int taken = stored.count();
            Map<String, Value> data = new LinkedHashMap<>();
            data.put("item", ProtoValues.str(id));
            if (taken <= 0) {
                this.finishMain(false, "inventory_full", data);
                return;
            }
            this.mob.take(it, taken);
            if (stored.remainder().isEmpty()) {
                it.discard();
            } else {
                it.setItem(stored.remainder().copy());
            }
            this.playAuto("pickup", CompanionEntity.MODE_ONCE, 0);
            data.put("count", ProtoValues.integer(taken));
            data.put("slot", ProtoValues.str(stored.slot()));
            data.put("equipped", ProtoValues.bool(stored.equipped()));
            this.finishMain(true, "", data);
        } else if (--this.repathCooldown <= 0) {
            this.mob.getNavigation().moveTo(it.getX(), it.getY(), it.getZ(), this.speed);
            this.repathCooldown = 10;
        }
    }

    private void tickGive(ServerLevel level, long now) {
        Entity t = this.targetEntity;
        if (!valid(t) || t.level() != this.mob.level()) {
            this.finishMain(false, "target_lost", null);
            return;
        }
        if (!this.mob.hasItem(this.wantedItem)) {
            this.finishMain(false, "item_missing", null);
            return;
        }
        if (now > this.actionDeadline) {
            this.finishMain(false, "timeout", null);
            return;
        }
        this.mob.getLookControl().setLookAt(t, 30.0F, 30.0F);
        if (this.mob.distanceTo(t) <= GIVE_DISTANCE) {
            this.mob.getNavigation().stop();
            ItemStack stack = this.mob.takeItem(this.wantedItem, this.count);
            if (stack.isEmpty()) {
                this.finishMain(false, "item_missing", null);
                return;
            }
            String id = CompanionEvents.itemId(stack);
            int total = stack.getCount();
            if (!this.giveDrop && t instanceof Player player) {
                player.getInventory().add(stack);
            }
            int dropped = 0;
            if (!stack.isEmpty()) {
                dropped = stack.getCount();
                ItemEntity drop = new ItemEntity(level, t.getX(), t.getY() + 0.25, t.getZ(), stack.copy());
                drop.setDeltaMovement(0.0, 0.1, 0.0); // cai no pé, não espalha
                // Pedido "solta no pé": o alvo pega na hora (sem a espera de quem joga com Q).
                if (this.giveDrop) {
                    drop.setNoPickUpDelay();
                } else {
                    drop.setDefaultPickUpDelay();
                }
                // "Jogado" por ele: não volta a pegar sozinho o que acabou de entregar.
                drop.setThrower(this.mob);
                level.addFreshEntity(drop);
                stack.setCount(0);
            }
            this.playAuto("give", CompanionEntity.MODE_ONCE, 0);
            Map<String, Value> data = new LinkedHashMap<>();
            data.put("item", ProtoValues.str(id));
            data.put("count", ProtoValues.integer(total));
            data.put("dropped", ProtoValues.integer(dropped));
            this.finishMain(true, "", data);
        } else if (--this.repathCooldown <= 0) {
            this.mob.getNavigation().moveTo(t, this.speed);
            this.repathCooldown = 10;
        }
    }

    private void tickLook(long now) {
        if (this.lookPos == null && this.lookEntity == null) {
            return;
        }
        Vec3 p;
        if (this.lookEntity != null) {
            if (!valid(this.lookEntity) || this.lookEntity.level() != this.mob.level()) {
                this.cancelLook("target_lost");
                return;
            }
            p = this.lookEntity.getEyePosition();
        } else {
            p = this.lookPos;
        }
        this.mob.getLookControl().setLookAt(p.x, p.y, p.z);
        if (!this.lookPending) {
            return;
        }
        double dx = p.x - this.mob.getX();
        double dz = p.z - this.mob.getZ();
        boolean facing;
        if (dx * dx + dz * dz < 0.01) {
            facing = true;
        } else {
            float wanted = (float) (Mth.atan2(dz, dx) * (180.0 / Math.PI)) - 90.0F;
            facing = Math.abs(Mth.wrapDegrees(wanted - this.mob.getYHeadRot())) < 10.0F;
        }
        if (facing) {
            this.lookPending = false;
            this.finishedEvent("look_at", true, "", null);
        } else if (now - this.lookStart > LOOK_TIMEOUT) {
            this.lookPending = false;
            this.finishedEvent("look_at", false, "timeout", null);
        }
    }

    private void tickAnimations(long now) {
        if (this.userFinishPending && now >= this.userFinishAt) {
            this.userFinishPending = false;
            this.finishedEvent("play_animation", true, "", animData(this.userAnim));
        }
        if (!this.userAnim.isEmpty() && this.userEndAt >= 0L && now >= this.userEndAt) {
            this.userAnim = "";
            this.userEndAt = -1L;
        }
        if (!this.autoAnim.isEmpty() && now >= this.autoEnd) {
            this.autoAnim = "";
        }
        String key;
        if (!this.autoAnim.isEmpty()) {
            key = "a:" + this.autoAnim + "@" + this.autoStart;
            if (!key.equals(this.appliedKey)) {
                this.mob.setAnimation(this.autoAnim, this.autoMode, this.autoDuration);
            }
        } else if (!this.userAnim.isEmpty()) {
            key = "u:" + this.userAnim + "@" + this.userStart;
            if (!key.equals(this.appliedKey)) {
                int remaining = this.userEndAt >= 0L ? (int) Math.max(1L, this.userEndAt - now) : 0;
                this.mob.setAnimation(this.userAnim, this.userMode, remaining);
            }
        } else {
            key = "";
            if (!key.equals(this.appliedKey)) {
                this.mob.clearAnimation();
            }
        }
        this.appliedKey = key;
    }

    // ================================================================== auxiliares

    private long now() {
        return this.mob.level().getGameTime();
    }

    private void begin(Action next, String name, int timeoutTicks) {
        if (this.action != Action.IDLE) {
            this.finishMain(false, "interrupted", null);
        }
        this.cancelLook("interrupted");
        // Ação nova: o que ele colocou na anterior deixa de ser "dele" e os caches da regra de quebra recomeçam.
        this.mob.breakRules().newTask();
        long now = this.now();
        this.action = next;
        this.actionName = name;
        this.actionStart = now;
        this.actionDeadline = now + timeoutTicks;
        this.speed = 1.0;
        this.repathCooldown = 0;
        this.failures = 0;
        this.hits = 0;
        // Animações que substituem a locomoção (sentar, dançar...) param quando ele precisa andar.
        CompanionAnimationSpecs.Spec spec = CompanionAnimationSpecs.get(this.userAnim);
        if (spec != null && spec.override()) {
            if (this.userFinishPending) {
                this.userFinishPending = false;
                this.finishedEvent("play_animation", false, "interrupted", animData(this.userAnim));
            }
            this.userAnim = "";
            this.userEndAt = -1L;
        }
    }

    private void finishMain(boolean success, String reason, Map<String, Value> data) {
        String name = this.actionName;
        Action was = this.action;
        this.action = Action.IDLE;
        this.actionName = "";
        this.targetPos = null;
        this.targetEntity = null;
        this.targetItem = null;
        this.wantedItem = null;
        this.searchMode = false;
        this.waitAnchor = null;
        this.mob.getNavigation().stop();
        if (was == Action.ATTACK) {
            this.mob.setTarget(null);
        }
        if (this.task != null) {
            // A tarefa para o que fazia (rachaduras, mesa colocada, arma) e monta os dados do fim.
            CompanionTask t = this.task;
            this.task = null;
            data = t.finish((ServerLevel) this.mob.level(), data);
        }
        this.finishedEvent(name, success, reason, data);
    }

    private void cancelLook(String reason) {
        if (this.lookPending) {
            this.lookPending = false;
            this.finishedEvent("look_at", false, reason, null);
        }
        this.lookPos = null;
        this.lookEntity = null;
    }

    private void finishedEvent(String action, boolean success, String reason, Map<String, Value> data) {
        CompanionEvents.actionFinished(this.mob, action, success, reason, data);
    }

    /** Animação automática (ataque, pegar, entregar, falar, quebrar). Pacote: usada pelas tarefas e pelo digger. */
    void playAuto(String name, int mode, int durationTicks) {
        CompanionAnimationSpecs.Spec spec = CompanionAnimationSpecs.get(name);
        if (spec == null) {
            return;
        }
        long now = this.now();
        this.autoAnim = name;
        this.autoMode = mode;
        this.autoDuration = durationTicks;
        this.autoStart = now;
        this.autoEnd = now + (durationTicks > 0 ? durationTicks : spec.lengthTicks());
    }

    private Map<String, Value> hitsData() {
        Map<String, Value> data = new LinkedHashMap<>();
        data.put("hits", ProtoValues.integer(this.hits));
        return data;
    }

    private static Map<String, Value> animData(String animation) {
        Map<String, Value> data = new LinkedHashMap<>();
        data.put("animation", ProtoValues.str(animation));
        return data;
    }

    private static boolean valid(Entity e) {
        return e != null && e.isAlive() && !e.isRemoved();
    }

    private ItemEntity findNearestItem(ServerLevel level) {
        AABB box = this.mob.getBoundingBox().inflate(this.radius);
        Item wanted = this.wantedItem;
        List<ItemEntity> items = level.getEntitiesOfClass(ItemEntity.class, box,
                e -> e.isAlive() && !e.getItem().isEmpty() && (wanted == null || e.getItem().getItem() == wanted));
        ItemEntity best = null;
        double bestD = Double.MAX_VALUE;
        double r2 = this.radius * this.radius;
        for (ItemEntity e : items) {
            double d = e.distanceToSqr(this.mob);
            if (d <= r2 && d < bestD) {
                best = e;
                bestD = d;
            }
        }
        return best;
    }

    /**
     * Teleporta para perto do alvo (como os pets vanilla): em chão firme; sem nenhum em volta, na água (o dono nadando ou
     * num barco). Com o alvo no ar, embaixo dele (até {@value #TELEPORT_DROP} blocos).
     */
    private boolean teleportNear(ServerLevel level, Entity target) {
        BlockPos base = target.blockPosition();
        for (int i = 0; i < TELEPORT_DROP && level.getBlockState(base.below()).getCollisionShape(level, base.below()).isEmpty()
                && level.getFluidState(base).isEmpty() && level.getFluidState(base.below()).isEmpty(); i++) {
            base = base.below();
        }
        return this.teleportAround(level, base, false) || this.teleportAround(level, base, true);
    }

    private boolean teleportAround(ServerLevel level, BlockPos base, boolean water) {
        for (int i = 0; i < 16; i++) {
            int dx = this.mob.getRandom().nextInt(5) - 2;
            int dz = this.mob.getRandom().nextInt(5) - 2;
            int dy = this.mob.getRandom().nextInt(3) - 1;
            if (Math.abs(dx) < 1 && Math.abs(dz) < 1) {
                continue;
            }
            BlockPos p = base.offset(dx, dy, dz);
            if (!level.hasChunkAt(p)) {
                continue;
            }
            BlockPos below = p.below();
            if (water) {
                if (!level.getFluidState(p).is(FluidTags.WATER) && !level.getFluidState(below).is(FluidTags.WATER)) {
                    continue;
                }
            } else if (level.getBlockState(below).getCollisionShape(level, below).isEmpty()
                    || !level.getFluidState(p).isEmpty()) {
                continue;
            }
            double x = p.getX() + 0.5;
            double y = p.getY();
            double z = p.getZ() + 0.5;
            AABB moved = this.mob.getBoundingBox().move(x - this.mob.getX(), y - this.mob.getY(), z - this.mob.getZ());
            if (!level.noCollision(this.mob, moved)) {
                continue;
            }
            this.mob.snapTo(x, y, z, this.mob.getYRot(), this.mob.getXRot());
            this.mob.getNavigation().stop();
            return true;
        }
        return false;
    }
}
