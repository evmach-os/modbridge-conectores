package com.evmach.modbridge.features.companion;

import com.evmach.modbridge.features.util.ProtoValues;
import com.evmach.modbridge.protocol.v1.Value;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import net.minecraft.core.BlockPos;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.tags.BlockTags;
import net.minecraft.tags.FluidTags;
import net.minecraft.util.Mth;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.material.FluidState;
import net.minecraft.world.phys.Vec3;

/**
 * Ação {@code walk} (protocolo 1.8, capacidade {@code companion.control}): anda pelos pontos, em ordem, SEM procurar
 * caminho — só controle motor ({@code MoveControl.setWantedPosition} ponto a ponto, pulo de 1 bloco pelo
 * {@code JumpControl}, nado pelo {@code FloatGoal}, escada de mão encostando). O caminho é do host. Mesmas regras do
 * walk do piloto automático do cliente ({@code WalkTask}/{@code Steering}):
 * <ul>
 *   <li>Ponto intermediário: a até {@value #WAYPOINT_RADIUS} m na horizontal (altura a até {@value #WAYPOINT_DY} m),
 *   ou já ultrapassado na direção do próximo. Último ponto: a até {@code arrive_m} (0 = {@value #DEFAULT_ARRIVE}).</li>
 *   <li>Ponto acima dele só conta como alcançado depois de SUBIR (a até {@value #WAYPOINT_ABOVE} m).</li>
 *   <li>Pula quando o ponto está ~1 bloco acima e perto, ou quando bate de frente num degrau de UM bloco com espaço
 *   para a cabeça; parede de 2 ou mais, nunca.</li>
 *   <li>Ponto perto e mais de {@value #MAX_STEP_UP} m acima por {@value #TOO_HIGH_TICKS} ticks → {@code stuck} (com
 *   {@code too_high}): saiu do caminho; o host acha outro.</li>
 *   <li>Perigo à frente (lava, fogo, bloco que machuca, queda de mais de {@value #MAX_FALL} blocos) por
 *   {@value #HAZARD_TICKS} ticks → {@code unsafe} (com {@code hazard}); parado enquanto isso.</li>
 *   <li>Sem avançar {@value #MIN_GAIN} m por ~3 s → {@code stuck} (tenta pular com 1 s e 2 s).</li>
 *   <li>Prazo: 2 s por ponto + 10 s → {@code timeout}.</li>
 * </ul>
 * Andamento: {@code companion.task_progress} a cada ponto (step "ponto", detail "i/n"). Fim: {@code position},
 * {@code reached}, {@code points}.
 */
final class CompanionWalkTask extends CompanionTask {
    static final double DEFAULT_ARRIVE = 0.5;
    static final double MIN_ARRIVE = 0.3;
    static final int MAX_POINTS = 1024;
    static final int MAX_FALL = 3;
    private static final double WAYPOINT_RADIUS = 0.5;
    /**
     * Onde o caminho muda de altura ele vai até o meio do bloco: o corpo tem 0,6 de largura, então a mais de 0,2 do centro
     * fica apoiado na borda (não cai num buraco de 1 bloco) ou bate a cabeça no teto da coluna do lado ao subir.
     */
    private static final double CENTER_RADIUS = 0.2;
    /** Na água ele boia: folga na altura do ponto, para cima e para baixo. */
    private static final double WATER_DY = 1.1;
    /** Quanto acima do ponto ele pode estar: menos que um bloco, senão contaria como descido ainda na borda do buraco. */
    private static final double WAYPOINT_BELOW = 0.6;
    /** Quanto o ponto pode estar acima dele: menos que um bloco, senão ele pularia o degrau e miraria 2 blocos acima. */
    private static final double WAYPOINT_ABOVE = 0.6;
    /** O que um pulo sobe. */
    private static final double MAX_STEP_UP = 1.3;
    private static final int TOO_HIGH_TICKS = 15;
    private static final int HAZARD_TICKS = 10;
    private static final int STUCK_TICKS = 60;
    private static final double MIN_GAIN = 0.25;
    /** Colunas laterais olhadas para lava/fogo (largura do corpo). */
    private static final double SIDE = 0.3;

    static final String HAZARD_LAVA = "lava";
    static final String HAZARD_FIRE = "fire";
    static final String HAZARD_DAMAGE = "damage";
    static final String HAZARD_FALL = "fall";

    private final List<Vec3> points;
    private final double arrive;
    private final double speed;

    private int index;
    private boolean arrivedFinal;
    private int hazardTicks;
    private String hazard = "";
    private int announced = -1;
    // travou
    private int stuckMarker = Integer.MIN_VALUE;
    private double stuckBest = Double.MAX_VALUE;
    private int stuckTicks;
    private int tooHighTicks;
    /** O meio da coluna onde começou, se o primeiro ponto é uma subida (null = já centralizado). */
    private Vec3 startCenter;
    private boolean begun;
    private int centerTicks;

    CompanionWalkTask(CompanionEntity mob, CompanionController controller, List<Vec3> points, double arriveM, double speed) {
        super(mob, controller, "walk");
        this.points = List.copyOf(points);
        this.arrive = arriveM > 0.0 ? Math.max(MIN_ARRIVE, arriveM) : DEFAULT_ARRIVE;
        this.speed = speed;
    }

    @Override
    int timeoutTicks() {
        return 20 * (10 + 2 * this.points.size());
    }

    @Override
    protected Result work(ServerLevel level, long now) {
        this.mob.getNavigation().stop(); // nada de pathfinding: só o controle de movimento
        Vec3 pos = this.mob.position();
        if (!this.begun) {
            this.begun = true;
            double rise = this.points.get(0).y - pos.y;
            if (rise > WAYPOINT_ABOVE && rise <= MAX_STEP_UP && this.mob.onGround()) {
                this.startCenter = Vec3.atBottomCenterOf(BlockPos.containing(pos.x, pos.y + 0.01, pos.z));
            }
        }
        if (this.startCenter != null) {
            if (horizontal(pos, this.startCenter) > CENTER_RADIUS && ++this.centerTicks < 20) {
                this.mob.getMoveControl().setWantedPosition(this.startCenter.x, pos.y, this.startCenter.z, 0.6 * this.speed);
                return null;
            }
            this.startCenter = null;
        }
        while (this.index < this.points.size() - 1 && this.reachedWaypoint(pos, this.index)) {
            this.index++;
        }
        Vec3 last = this.points.get(this.points.size() - 1);
        if (this.index == this.points.size() - 1 && this.arrived(pos, last)) {
            this.arrivedFinal = true;
            return Result.ok();
        }
        if (this.index != this.announced) {
            this.announced = this.index;
            int n = this.points.size();
            this.emit("ponto", (this.index + 1) + "/" + n, (double) this.index / n);
        }
        Vec3 target = this.points.get(this.index);
        Vec3 look = target;
        if (this.index < this.points.size() - 1 && horizontal(pos, target) < 0.35) {
            look = this.points.get(this.index + 1);
        }
        this.mob.getLookControl().setLookAt(look.x, look.y + this.mob.getEyeHeight(), look.z);

        String danger = this.drive(level, pos, target);
        if (danger != null) {
            this.hazard = danger;
            if (++this.hazardTicks >= HAZARD_TICKS) {
                Map<String, Value> extra = new LinkedHashMap<>();
                extra.put("hazard", ProtoValues.str(danger));
                return Result.fail("unsafe", extra);
            }
            return null;
        }
        this.hazardTicks = 0;
        if (this.tooHigh(pos, target)) {
            Map<String, Value> extra = new LinkedHashMap<>();
            extra.put("too_high", ProtoValues.num(target.y - pos.y));
            return Result.fail("stuck", extra);
        }
        if (this.stuck(this.index, pos.distanceTo(target))) {
            return Result.fail("stuck");
        }
        if ((this.stuckTicks == 20 || this.stuckTicks == 40) && this.mob.onGround() && canHop(level, pos, target)) {
            this.mob.getJumpControl().jump(); // tenta destravar
        }
        return null;
    }

    /** Um tick de "andar até o ponto": perigo à frente (e não anda) ou null se mandou andar. */
    private String drive(ServerLevel level, Vec3 pos, Vec3 target) {
        double dx = target.x - pos.x;
        double dz = target.z - pos.z;
        double h = Math.sqrt(dx * dx + dz * dz);
        double dy = target.y - pos.y;
        if (h > 0.08) {
            String danger = this.hazardAhead(level, pos, dx / h, dz / h, h);
            if (danger != null) {
                return danger; // sem setWantedPosition neste tick o MoveControl para
            }
        }
        // Em cima do buraco: devagar, para cair nele em vez de passar por cima.
        double pace = dy < -WAYPOINT_BELOW && h < 0.8 ? 0.6 * this.speed : this.speed;
        this.mob.getMoveControl().setWantedPosition(target.x, target.y, target.z, pace);
        boolean jump;
        if (this.mob.isInWater() || this.mob.isInLava()) {
            jump = dy > -0.4 || this.mob.horizontalCollision;
        } else if (this.mob.onClimbable()) {
            jump = dy > 0.3;
        } else if (this.mob.onGround()) {
            boolean stepUp = dy > WAYPOINT_ABOVE && dy <= MAX_STEP_UP && h < 1.4;
            boolean bump = this.mob.horizontalCollision && h > 0.35 && dy > -0.6 && dy <= MAX_STEP_UP
                    && canHop(level, pos, target);
            jump = stepUp || bump;
        } else {
            jump = false;
        }
        if (jump) {
            this.mob.getJumpControl().jump();
        }
        return null;
    }

    /** No chão, perto do ponto e com ele mais alto que um pulo: não chega por aqui. */
    private boolean tooHigh(Vec3 pos, Vec3 target) {
        boolean high = this.mob.onGround() && !this.mob.isInWater() && !this.mob.onClimbable()
                && target.y - pos.y > MAX_STEP_UP && horizontal(pos, target) < 1.6;
        this.tooHighTicks = high ? this.tooHighTicks + 1 : 0;
        return this.tooHighTicks >= TOO_HIGH_TICKS;
    }

    /**
     * O degrau à frente dá para subir pulando? Exatamente um bloco (a célula dos pés tem colisão, a de cima não) e com
     * espaço para a cabeça (acima dela, e duas acima do degrau). Parede de 2 ou 3 blocos: não adianta pular.
     */
    static boolean canHop(ServerLevel level, Vec3 pos, Vec3 target) {
        double dx = target.x - pos.x;
        double dz = target.z - pos.z;
        double h = Math.sqrt(dx * dx + dz * dz);
        if (h < 1.0E-3) {
            return false;
        }
        BlockPos feet = BlockPos.containing(pos.x, pos.y + 0.01, pos.z);
        BlockPos front = BlockPos.containing(pos.x + dx / h * 0.8, pos.y + 0.01, pos.z + dz / h * 0.8);
        return free(level, feet.above(2)) && free(level, front.above(1)) && free(level, front.above(2));
    }

    private static boolean free(ServerLevel level, BlockPos p) {
        return level.getBlockState(p).getCollisionShape(level, p).isEmpty();
    }

    private boolean stuck(int marker, double distance) {
        if (marker != this.stuckMarker || distance < this.stuckBest - MIN_GAIN) {
            this.stuckMarker = marker;
            this.stuckBest = distance;
            this.stuckTicks = 0;
            return false;
        }
        this.stuckTicks++;
        return this.stuckTicks >= STUCK_TICKS;
    }

    // ================================================================== perigos (como o Steering do cliente)

    private String hazardAhead(ServerLevel level, Vec3 pos, double ux, double uz, double distToTarget) {
        double v = this.mob.getDeltaMovement().horizontalDistance();
        double far = Math.min(distToTarget + 0.3, 0.75 + v * 3.0);
        double near = Math.min(0.5, far);
        boolean noFall = this.mob.isInWater() || this.mob.onClimbable();
        for (double d : new double[] {near, far}) {
            double x = pos.x + ux * d;
            double z = pos.z + uz * d;
            String danger = column(level, x, pos.y, z, !noFall);
            if (danger != null) {
                return danger;
            }
            for (int side = -1; side <= 1; side += 2) {
                String lateral = column(level, x - uz * SIDE * side, pos.y, z + ux * SIDE * side, false);
                if (lateral != null) {
                    return lateral;
                }
            }
        }
        return null;
    }

    private static String column(ServerLevel level, double x, double y, double z, boolean checkFall) {
        BlockPos feet = new BlockPos(Mth.floor(x), Mth.floor(y + 0.01), Mth.floor(z));
        if (!level.isLoaded(feet)) {
            return null; // não sabe: o "travou" decide
        }
        for (int k = 0; k <= 1; k++) {
            String hurt = hurtful(level.getBlockState(feet.above(k)));
            if (hurt != null) {
                return hurt;
            }
        }
        BlockState feetState = level.getBlockState(feet);
        if (!feetState.getCollisionShape(level, feet).isEmpty()) {
            String ground = hurtfulGround(feetState); // degrau: o pé vai para cima dele
            return ground != null ? ground : hurtful(level.getBlockState(feet.above(2)));
        }
        if (!checkFall) {
            return null;
        }
        int drop = 0;
        for (int k = 1; k <= MAX_FALL + 2; k++) {
            BlockPos c = feet.below(k);
            BlockState s = level.getBlockState(c);
            FluidState fluid = s.getFluidState();
            if (fluid.is(FluidTags.LAVA)) {
                return HAZARD_LAVA;
            }
            if (fluid.is(FluidTags.WATER) || s.is(BlockTags.CLIMBABLE)) {
                return null; // água amortece; escada de mão segura
            }
            if (!s.getCollisionShape(level, c).isEmpty()) {
                return hurtfulGround(s);
            }
            drop++;
            if (drop > MAX_FALL) {
                return HAZARD_FALL;
            }
        }
        return HAZARD_FALL;
    }

    private static String hurtful(BlockState state) {
        if (state.getFluidState().is(FluidTags.LAVA)) {
            return HAZARD_LAVA;
        }
        if (state.is(BlockTags.FIRE) || state.is(BlockTags.CAMPFIRES)) {
            return HAZARD_FIRE;
        }
        if (state.is(Blocks.CACTUS) || state.is(Blocks.SWEET_BERRY_BUSH) || state.is(Blocks.WITHER_ROSE)
                || state.is(Blocks.POWDER_SNOW)) {
            return HAZARD_DAMAGE;
        }
        return null;
    }

    private static String hurtfulGround(BlockState state) {
        if (state.is(Blocks.MAGMA_BLOCK)) {
            return HAZARD_DAMAGE;
        }
        if (state.is(BlockTags.CAMPFIRES)) {
            return HAZARD_FIRE;
        }
        return null;
    }

    // ================================================================== chegada

    private boolean reachedWaypoint(Vec3 pos, int i) {
        Vec3 p = this.points.get(i);
        double h = horizontal(pos, p);
        double above = p.y - pos.y;
        boolean water = this.mob.isInWater();
        if (above > (water ? WATER_DY : WAYPOINT_ABOVE) || -above > (water ? WATER_DY : WAYPOINT_BELOW)) {
            return false;
        }
        Vec3 next = this.points.get(i + 1);
        if (!water && next.y - p.y > WAYPOINT_ABOVE && this.stuckTicks < 25) {
            return h <= CENTER_RADIUS; // daqui ele sobe: do meio do bloco (se algo não deixa, vale o raio comum)
        }
        if (h < WAYPOINT_RADIUS) {
            return true;
        }
        double sx = next.x - p.x;
        double sz = next.z - p.z;
        double rx = pos.x - p.x;
        double rz = pos.z - p.z;
        return h < 1.2 && sx * rx + sz * rz > 0.0;
    }

    private boolean arrived(Vec3 pos, Vec3 last) {
        double h = horizontal(pos, last);
        double dy = Math.abs(pos.y - last.y);
        // Chegada precisa (o padrão): na altura do ponto, não um bloco acima (na borda do buraco) nem abaixo (no pé do degrau).
        double high = this.arrive > DEFAULT_ARRIVE ? Math.max(this.arrive, 1.0) : this.mob.isInWater() ? WATER_DY : WAYPOINT_BELOW;
        return (h <= this.arrive && dy <= high) || pos.distanceTo(last) <= this.arrive;
    }

    private static double horizontal(Vec3 a, Vec3 b) {
        double dx = a.x - b.x;
        double dz = a.z - b.z;
        return Math.sqrt(dx * dx + dz * dz);
    }

    @Override
    protected void interruptWork(ServerLevel level) {
        this.mob.getNavigation().stop();
        this.mob.getMoveControl().setWait();
    }

    @Override
    protected Map<String, Value> data() {
        Map<String, Value> d = new LinkedHashMap<>();
        d.put("position", ProtoValues.vec3(this.mob.position()));
        d.put("reached", ProtoValues.integer(this.arrivedFinal ? this.points.size() : this.index));
        d.put("points", ProtoValues.integer(this.points.size()));
        if (!this.hazard.isEmpty()) {
            d.put("last_hazard", ProtoValues.str(this.hazard));
        }
        return d;
    }
}
