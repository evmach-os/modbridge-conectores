package com.evmach.modbridge.features.companion;

import java.util.List;
import java.util.Locale;
import java.util.Set;

/**
 * Expressões da viseira do companheiro (protocolo 1.6), lado servidor.
 *
 * <p>A expressão efetiva é calculada aqui a cada tick e vai para os dados sincronizados da entidade
 * ({@code DATA_FACE}, desde quando e até quando); o cliente só escolhe o quadro pelo tempo
 * ({@code CompanionFaceTextures}). Ordem:
 * <ol>
 *   <li>desligado → {@code off} (viseira apagada); inicializando → {@code booting};</li>
 *   <li>a mais recente entre as temporárias: forçada pelo script ({@code expression}), dor ({@code hurt}),
 *       presente ({@code surprised}; minério → {@code love}), cura com minério ({@code love}) e fala
 *       ({@code talking}, enquanto dura a animação "talk" do {@code say});</li>
 *   <li>automática pela ação/estado: atacando → {@code angry}; vida &lt; 35% → {@code sad}; minerando,
 *       fabricando, obtendo... → {@code focused}; parado (sem ação ou seguindo) há 10 s → {@code resting};
 *       seguindo/entregando → {@code happy}; senão {@code neutral}.</li>
 * </ol>
 */
public final class CompanionFace {
    public static final String NEUTRAL = "neutral";
    public static final String HAPPY = "happy";
    public static final String ANGRY = "angry";
    public static final String RESTING = "resting";
    public static final String THINKING = "thinking";
    public static final String FOCUSED = "focused";
    public static final String SURPRISED = "surprised";
    public static final String HURT = "hurt";
    public static final String SAD = "sad";
    public static final String LOVE = "love";
    public static final String TALKING = "talking";
    /** Volta ao automático (CompanionExpression.face). */
    public static final String AUTO = "auto";
    /** Internas (não aceitas por {@code expression}): viseira apagada e tela "inicializando". */
    public static final String OFF = "off";
    public static final String BOOTING = "booting";

    /** Expressões aceitas por {@code CompanionExpression.face} (além de "auto"). */
    public static final List<String> FACES = List.of(NEUTRAL, HAPPY, ANGRY, RESTING, THINKING, FOCUSED, SURPRISED,
            HURT, SAD, LOVE, TALKING);

    /** Antena (CompanionExpression.antenna): apagada (padrão), acesa (IA conectada), piscando (IA pensando). */
    public static final int ANTENNA_OFF = 0;
    public static final int ANTENNA_ON = 1;
    public static final int ANTENNA_BLINK = 2;

    static final int HURT_TICKS = 12;
    static final int SURPRISED_TICKS = 30;
    static final int LOVE_TICKS = 50;
    static final int TALK_DEFAULT_TICKS = 60;
    /**
     * Sem nada acontecendo por este tempo → resting (zZ): ele parado, o dono parado (ou longe), sem monstro por perto e
     * sem conversa. 30 s: antes era 10 s e só contava o movimento dele, então aparecia sempre que parava ao seguir.
     */
    static final int REST_AFTER_TICKS = 20 * 30;
    /** A cada quanto olha em volta (dono andando, monstro perto) para decidir se "tem algo acontecendo". */
    private static final int AROUND_CHECK_TICKS = 20;
    private static final double OWNER_NEAR = 16.0;
    private static final double MONSTER_NEAR = 12.0;
    static final float SAD_BELOW = 0.35F;

    /** Ações de trabalho (protocolo 1.4 mine; 1.6 craft/place/explore/obtain/staircase) → focused. */
    private static final Set<String> WORK = Set.of("mine", "craft", "place", "explore", "obtain", "staircase", "pick_up");
    private static final Set<String> HAPPY_ACTIONS = Set.of("follow", "give");
    private static final Set<String> CAN_REST = Set.of("idle", "follow", "look_at");

    /** Uma expressão temporária: a face, quando começou e até quando (-1 = sem prazo). */
    private static final class Slot {
        String face = "";
        long start;
        long until = -1L;

        boolean active(long now) {
            return !this.face.isEmpty() && (this.until < 0L || now < this.until);
        }

        void set(String face, long start, long until) {
            this.face = face;
            this.start = start;
            this.until = until;
        }

        void clear() {
            this.face = "";
            this.until = -1L;
        }
    }

    private final CompanionEntity mob;
    private final Slot forced = new Slot();
    private final Slot hurt = new Slot();
    private final Slot gift = new Slot();
    private final Slot talk = new Slot();
    private final Slot[] slots = {this.forced, this.hurt, this.gift, this.talk};
    private long talkAnimSeen = Long.MIN_VALUE;
    private long lastActiveAt;
    private long nextAroundCheck;
    private boolean aroundBusy;
    private net.minecraft.world.phys.Vec3 ownerLastPos;
    private String lastAction = "";
    private String applied = "";
    private long appliedSince;

    CompanionFace(CompanionEntity mob) {
        this.mob = mob;
    }

    /** Nome da antena ("off" | "on" | "blink") → modo; -1 se desconhecido. */
    public static int antennaMode(String name) {
        if (name == null) {
            return -1;
        }
        return switch (name.trim().toLowerCase(Locale.ROOT)) {
            case "off" -> ANTENNA_OFF;
            case "on" -> ANTENNA_ON;
            case "blink" -> ANTENNA_BLINK;
            default -> -1;
        };
    }

    public static String antennaName(int mode) {
        return switch (mode) {
            case ANTENNA_ON -> "on";
            case ANTENNA_BLINK -> "blink";
            default -> "off";
        };
    }

    // ------------------------------------------------------------------ entradas

    /**
     * Força uma expressão (protocolo 1.6, {@code expression}): vazio não muda nada; "auto" volta ao
     * automático; {@code durationMs} &lt;= 0 = até "auto" ou outra expressão forçada.
     */
    void force(String face, long durationMs) {
        if (face == null || face.isEmpty()) {
            return;
        }
        if (AUTO.equals(face)) {
            this.forced.clear();
            return;
        }
        long now = this.now();
        long until = durationMs > 0L ? now + Math.max(1L, durationMs / 50L) : -1L;
        this.forced.set(face, now, until);
        this.lastActiveAt = now;
    }

    /** Expressão forçada em vigor ("" = automático). */
    String forcedFace() {
        return this.forced.active(this.now()) ? this.forced.face : "";
    }

    /** Levou dano: {@code hurt} por um instante. */
    void onHurt() {
        long now = this.now();
        this.hurt.set(HURT, now, now + HURT_TICKS);
        this.lastActiveAt = now;
    }

    /** Recebeu um item de alguém: {@code surprised}; minério (cura) → {@code love}. */
    void onGift(boolean ore) {
        long now = this.now();
        this.gift.set(ore ? LOVE : SURPRISED, now, now + (ore ? LOVE_TICKS : SURPRISED_TICKS));
        this.lastActiveAt = now;
    }

    /** Curou com minério: {@code love}. */
    void onHealed() {
        long now = this.now();
        this.gift.set(LOVE, now, now + LOVE_TICKS);
        this.lastActiveAt = now;
    }

    // ------------------------------------------------------------------ tick

    /** A cada tick do servidor (depois do controlador): detecta fala/movimento e aplica a expressão. */
    void tick() {
        long now = this.now();
        // say → o controlador toca "talk" pelo tempo da fala: talking enquanto ela dura.
        if ("talk".equals(this.mob.getAnimationName()) && this.mob.getAnimationStart() != this.talkAnimSeen) {
            this.talkAnimSeen = this.mob.getAnimationStart();
            int ticks = this.mob.getAnimationDuration() > 0 ? this.mob.getAnimationDuration() : TALK_DEFAULT_TICKS;
            this.talk.set(TALKING, now, this.talkAnimSeen + ticks);
            this.lastActiveAt = now;
        }
        String action = this.mob.isPoweredOff() ? "idle" : this.mob.controller().currentAction();
        boolean moving = this.mob.getNavigation().isInProgress()
                || this.mob.getDeltaMovement().horizontalDistanceSqr() > 1.0E-4;
        if (moving || !action.equals(this.lastAction) || this.mob.isPoweredOff() || this.somethingAround(now)) {
            this.lastActiveAt = now;
        }
        this.lastAction = action;
        this.apply(now, action);
    }

    /** Recalcula e grava agora (ex.: logo depois de um {@code expression}, para a resposta já mostrar). */
    void refresh() {
        long now = this.now();
        this.apply(now, this.mob.isPoweredOff() ? "idle" : this.mob.controller().currentAction());
    }

    private void apply(long now, String action) {
        String face;
        long until = -1L;
        int power = this.mob.getPowerState();
        if (power == CompanionEntity.POWER_OFF) {
            face = OFF;
        } else if (power == CompanionEntity.POWER_BOOTING) {
            face = BOOTING;
            until = this.mob.getPowerSince() + CompanionVitals.BOOT_TICKS;
        } else {
            Slot best = null;
            for (Slot s : this.slots) {
                if (s.active(now) && (best == null || s.start >= best.start)) {
                    best = s;
                }
            }
            if (best != null) {
                face = best.face;
                until = best.until;
            } else {
                face = this.automatic(now, action);
            }
        }
        if (!face.equals(this.applied)) {
            this.applied = face;
            this.appliedSince = now;
        }
        this.mob.setFaceData(face, this.appliedSince, until);
    }

    /** O dono andando perto ou um monstro por perto: não é hora de descansar (olha a cada segundo). */
    private boolean somethingAround(long now) {
        if (now < this.nextAroundCheck) {
            return this.aroundBusy;
        }
        this.nextAroundCheck = now + AROUND_CHECK_TICKS;
        boolean busy = false;
        net.minecraft.world.entity.Entity owner = this.mob.getOwner();
        if (owner != null && owner.level() == this.mob.level() && owner.distanceToSqr(this.mob) <= OWNER_NEAR * OWNER_NEAR) {
            net.minecraft.world.phys.Vec3 at = owner.position();
            busy = this.ownerLastPos != null && at.distanceToSqr(this.ownerLastPos) > 0.25; // andou mais de 0,5 bloco em 1 s
            this.ownerLastPos = at;
        } else {
            this.ownerLastPos = null;
        }
        if (!busy) {
            busy = !this.mob.level().getEntitiesOfClass(net.minecraft.world.entity.monster.Monster.class,
                    this.mob.getBoundingBox().inflate(MONSTER_NEAR), net.minecraft.world.entity.LivingEntity::isAlive).isEmpty();
        }
        this.aroundBusy = busy;
        return busy;
    }

    private String automatic(long now, String action) {
        if ("attack".equals(action)) {
            return ANGRY;
        }
        if (this.mob.getHealth() < this.mob.getMaxHealth() * SAD_BELOW) {
            return SAD;
        }
        if (WORK.contains(action)) {
            return FOCUSED;
        }
        if (CAN_REST.contains(action) && now - this.lastActiveAt >= REST_AFTER_TICKS) {
            return RESTING;
        }
        if (HAPPY_ACTIONS.contains(action)) {
            return HAPPY;
        }
        return NEUTRAL;
    }

    private long now() {
        return this.mob.level().getGameTime();
    }
}
