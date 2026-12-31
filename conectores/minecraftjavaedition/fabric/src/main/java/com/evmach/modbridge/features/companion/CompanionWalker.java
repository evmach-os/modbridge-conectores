package com.evmach.modbridge.features.companion;

import net.minecraft.core.BlockPos;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.util.Mth;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.ai.navigation.PathNavigation;
import net.minecraft.world.level.levelgen.Heightmap;
import net.minecraft.world.level.pathfinder.Path;
import net.minecraft.world.phys.Vec3;

/**
 * Leva o companheiro até um ponto (ou até uma entidade) pelo navegador do jogo, em trechos de até ~36 blocos
 * (o alcance do pathfinder é limitado), recalculando quando o caminho acaba, trava ou o alvo se move. O
 * pathfinder já evita lava e quedas maiores que 3 blocos (sem alvo de ataque). Falha depois de várias
 * tentativas sem progresso.
 */
final class CompanionWalker {
    enum Status { RUNNING, ARRIVED, FAILED }

    private static final int REPATH_INTERVAL = 20;
    private static final int NO_PROGRESS_TICKS = 20 * 8;
    private static final int MAX_FAILURES = 3;
    /** Quantas vezes o limite de nós do jogo, quando a busca normal não chega. */
    private static final float WIDE_SEARCH = 5.0F;
    /** Trecho máximo de um caminho (o alcance do pathfinder é limitado). Pacote: também o seguir. */
    static final double MAX_SEGMENT = 36.0;

    private final CompanionEntity mob;
    private Vec3 goal;
    private Entity goalEntity;
    private double arrive = 1.5;
    private double speed = 1.0;
    private int repathCooldown;
    private int failures;
    private double best = Double.MAX_VALUE;
    private long lastProgress;
    private boolean pathing;
    private Vec3 lastAim;

    CompanionWalker(CompanionEntity mob) {
        this.mob = mob;
    }

    /** Anda até {@code goal} (pés), chegando a até {@code arrive} blocos na horizontal. */
    CompanionWalker to(Vec3 goal, double arrive, long now) {
        this.goal = goal;
        this.goalEntity = null;
        return this.reset(arrive, now);
    }

    CompanionWalker to(BlockPos feet, double arrive, long now) {
        return this.to(Vec3.atBottomCenterOf(feet), arrive, now);
    }

    /** Anda até a entidade (que pode se mover), parando a {@code arrive} blocos dela. */
    CompanionWalker follow(Entity target, double arrive, long now) {
        this.goal = null;
        this.goalEntity = target;
        return this.reset(arrive, now);
    }

    CompanionWalker speed(double speed) {
        this.speed = speed;
        return this;
    }

    private CompanionWalker reset(double arrive, long now) {
        this.arrive = Math.max(0.5, arrive);
        this.repathCooldown = 0;
        this.failures = 0;
        this.best = Double.MAX_VALUE;
        this.lastProgress = now;
        this.pathing = false;
        this.lastAim = null;
        return this;
    }

    void stop() {
        this.mob.getNavigation().stop();
        this.pathing = false;
    }

    /** Distância (3D) até o destino. */
    double distance() {
        Vec3 g = this.target();
        return g == null ? Double.MAX_VALUE : this.mob.position().distanceTo(g);
    }

    private Vec3 target() {
        return this.goalEntity != null ? this.goalEntity.position() : this.goal;
    }

    Status tick(ServerLevel level, long now) {
        if (this.goalEntity != null && (!this.goalEntity.isAlive() || this.goalEntity.level() != this.mob.level())) {
            this.stop();
            return Status.FAILED;
        }
        Vec3 g = this.target();
        if (g == null) {
            return Status.FAILED;
        }
        double dx = g.x - this.mob.getX();
        double dz = g.z - this.mob.getZ();
        double dy = g.y - this.mob.getY();
        double horizontal = Math.sqrt(dx * dx + dz * dz);
        if (horizontal <= this.arrive && Math.abs(dy) <= Math.max(1.5, this.arrive)) {
            this.stop();
            return Status.ARRIVED;
        }
        double d = Math.sqrt(horizontal * horizontal + dy * dy);
        if (d < this.best - 0.75) {
            this.best = d;
            this.lastProgress = now;
        } else if (now - this.lastProgress > NO_PROGRESS_TICKS) {
            this.failures++;
            this.lastProgress = now;
            this.best = d;
            this.pathing = false;
            this.repathCooldown = 0;
            if (this.failures >= MAX_FAILURES) {
                this.stop();
                return Status.FAILED;
            }
        }
        PathNavigation nav = this.mob.getNavigation();
        if (this.repathCooldown > 0) {
            this.repathCooldown--;
        }
        boolean moved = this.goalEntity != null && this.lastAim != null && this.lastAim.distanceToSqr(g) > 4.0;
        if (this.repathCooldown <= 0 && (!this.pathing || nav.isDone() || nav.isStuck() || moved)) {
            Vec3 aim = d > MAX_SEGMENT ? waypointToward(level, this.mob.position(), g, MAX_SEGMENT * 0.8) : g;
            Path path = findPath(this.mob, BlockPos.containing(aim), Math.max(0, (int) Math.floor(this.arrive)));
            if (path == null || !worthWalking(path, this.mob.position(), aim)) {
                this.failures++;
                this.pathing = false;
                this.repathCooldown = REPATH_INTERVAL;
                if (this.failures >= MAX_FAILURES) {
                    this.stop();
                    return Status.FAILED;
                }
            } else {
                nav.moveTo(path, this.speed);
                this.pathing = true;
                this.repathCooldown = this.goalEntity != null ? 10 : REPATH_INTERVAL;
                this.lastAim = g;
            }
        }
        return Status.RUNNING;
    }

    /**
     * O caminho do navegador do jogo; se ele não chega (o limite padrão de nós é pequeno para morro e floresta),
     * procura de novo com {@value #WIDE_SEARCH} vezes o limite. Pode voltar parcial (ver {@link #worthWalking}) ou null.
     */
    static Path findPath(CompanionEntity mob, BlockPos to, int accuracy) {
        PathNavigation nav = mob.getNavigation();
        Path path = nav.createPath(to, accuracy);
        if (path != null && path.canReach()) {
            return path;
        }
        nav.stop(); // com um caminho em andamento para o mesmo ponto, o createPath devolveria esse mesmo
        nav.setMaxVisitedNodesMultiplier(WIDE_SEARCH);
        try {
            Path wide = nav.createPath(to, accuracy);
            return wide != null ? wide : path;
        } finally {
            nav.resetMaxVisitedNodesMultiplier();
        }
    }

    /**
     * Vale andar por este caminho? Sim se chega; parcial, só se o fim dele fica pelo menos 2 blocos mais perto — senão é
     * o pé de uma parede (ele ficaria ali pulando) e quem chamou deve desistir, para o caminho do host assumir.
     */
    static boolean worthWalking(Path path, Vec3 from, Vec3 goal) {
        if (path.canReach()) {
            return true;
        }
        if (path.getEndNode() == null) {
            return false;
        }
        Vec3 end = Vec3.atBottomCenterOf(path.getEndNode().asBlockPos());
        return end.distanceTo(goal) < from.distanceTo(goal) - 2.0;
    }

    /**
     * Ponto intermediário a até {@code step} blocos (na horizontal) de {@code from} na direção de {@code g} (aqui,
     * ~29 blocos), na superfície (ou na altura interpolada, no subsolo). Pacote: também o seguir (trechos longos).
     */
    static Vec3 waypointToward(ServerLevel level, Vec3 from, Vec3 g, double step) {
        double hx = g.x - from.x;
        double hz = g.z - from.z;
        double horizontal = Math.sqrt(hx * hx + hz * hz);
        double f = horizontal < 1.0 ? 1.0 : Math.min(1.0, step / horizontal);
        double x = from.x + hx * f;
        double z = from.z + hz * f;
        double y = from.y + (g.y - from.y) * f;
        int bx = Mth.floor(x);
        int bz = Mth.floor(z);
        if (level.hasChunkAt(new BlockPos(bx, (int) y, bz))) {
            int surface = level.getHeight(Heightmap.Types.MOTION_BLOCKING_NO_LEAVES, bx, bz);
            // Na superfície (ele e o destino perto dela) usa a altura do terreno; no subsolo, a interpolada.
            if (Math.abs(from.y - surface) < 12.0 || Math.abs(g.y - surface) < 12.0) {
                y = surface;
            }
        }
        return new Vec3(bx + 0.5, y, bz + 0.5);
    }
}
