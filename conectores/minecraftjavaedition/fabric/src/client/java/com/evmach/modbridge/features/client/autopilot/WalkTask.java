package com.evmach.modbridge.features.client.autopilot;

import java.util.List;
import java.util.Map;

import com.evmach.modbridge.core.Values;
import com.evmach.modbridge.protocol.v1.Value;

import net.minecraft.world.phys.Vec3;

/**
 * {@code walk}: segue os pontos (normalmente o {@code path} do servidor) com teclas e mira suave, como um jogador.
 * Um ponto intermediário conta quando o jogador chega a ~0,5 m dele (ou já passou dele, na direção do próximo); o
 * último, quando chega a {@code arrive_m}. Pula degraus, nada, sobe escada de mão, corre com {@code sprint} (menos
 * perto do fim). Para diante de lava/queda (reason {@code unsafe} se o perigo não sai do caminho em 0,5 s) e termina
 * com {@code stuck} se não avança por ~3 s. Andamento em {@code player.task_progress} (ponto atual/total, no máximo
 * 2 por segundo).
 */
final class WalkTask extends AutopilotTask {
    static final double DEFAULT_ARRIVE = 0.5;
    static final double MIN_ARRIVE = 0.3;
    /** Ponto intermediário alcançado (m, na horizontal). */
    private static final double WAYPOINT_RADIUS = 0.5;
    /** Quanto acima de um ponto intermediário ele pode estar, descendo (m). */
    private static final double WAYPOINT_DY = 1.1;
    /** Quanto o ponto pode estar acima dele (m): menos que um bloco (o degrau ainda não subido não conta). */
    private static final double WAYPOINT_ABOVE = 0.6;
    /** Perigo à frente por este tempo (ticks) sem sair → unsafe. */
    private static final int HAZARD_TICKS = 10;
    /** Limite total de uma caminhada (ticks; 10 min). */
    private static final int MAX_TICKS = 20 * 600;

    private final List<Vec3> points;
    private final double arrive;
    private final boolean sprint;
    private final Steering.StuckWatch stuck = new Steering.StuckWatch();

    private int index;
    private int ticks;
    private int hazardTicks;
    private String lastHazard = "";
    private Vec3 lastPos;
    private double walked;
    private boolean arrivedFinal;

    WalkTask(long requestId, List<Vec3> points, double arriveM, boolean sprint) {
        super("walk", requestId);
        this.points = List.copyOf(points);
        this.arrive = arriveM > 0.0 ? Math.max(MIN_ARRIVE, arriveM) : DEFAULT_ARRIVE;
        this.sprint = sprint;
    }

    @Override
    void describeStart(Map<String, Value> data) {
        data.put("points", Values.of(points.size()));
        data.put("arrive_m", Values.of(arrive));
        data.put("sprint", Values.of(sprint));
    }

    @Override
    Outcome tick(Pilot pilot) {
        if (++ticks > MAX_TICKS) {
            return Outcome.fail("timeout");
        }
        Vec3 pos = pilot.player.position();
        if (lastPos != null) {
            walked += pos.distanceTo(lastPos);
        }
        lastPos = pos;
        int before = index;
        while (index < points.size() - 1 && reachedWaypoint(pos, index, pilot.player.isInWater())) {
            index++;
        }
        Vec3 last = points.get(points.size() - 1);
        if (index == points.size() - 1 && arrived(pos, last)) {
            pilot.controls.halt();
            arrivedFinal = true;
            return Outcome.ok();
        }
        Vec3 target = points.get(index);
        if (index != before || ticks == 1) {
            int n = points.size();
            pilot.progress(this, "ponto", (index + 1) + "/" + n, (double) index / n, 500L,
                    Map.of("point", Values.of(index + 1), "points", Values.of(n)));
        }
        // Olha para o ponto atual (ou o seguinte, se já está em cima do atual: a mira não gira à toa), na altura dos olhos.
        Vec3 look = target;
        if (index < points.size() - 1 && horizontal(pos, target) < 0.35) {
            look = points.get(index + 1);
        }
        pilot.aim.lookAt(pilot.player, new Vec3(look.x, look.y + pilot.player.getEyeHeight(), look.z), -35.0F, 35.0F);

        double slowRadius = index == points.size() - 1 ? Math.max(2.0, arrive + 1.5) : 0.0;
        String hazard = Steering.drive(pilot.controls, pilot.player, pilot.level, target, sprint, slowRadius);
        if (hazard != null) {
            lastHazard = hazard;
            if (++hazardTicks >= HAZARD_TICKS) {
                return Outcome.fail("unsafe").with("hazard", Values.of(hazard));
            }
            return null;
        }
        hazardTicks = 0;
        double distance = pos.distanceTo(target);
        if (stuck.update(index, distance)) {
            return Outcome.fail("stuck");
        }
        double left = horizontal(pos, target);
        if (stuck.wantsHop() && left > 0.01
                && Steering.canHop(pilot.level, pos, (target.x - pos.x) / left, (target.z - pos.z) / left)) {
            Steering.hop(pilot.controls);
        }
        return null;
    }

    @Override
    void describeEnd(Pilot pilot, Map<String, Value> data) {
        data.put("points", Values.of(points.size()));
        // Pontos alcançados (todos no sucesso; senão os que ficaram para trás).
        data.put("reached", Values.of(arrivedFinal ? points.size() : index));
        data.put("distance", Values.of(walked));
        if (pilot.player != null) {
            Vec3 pos = pilot.player.position();
            data.put("position", Pilot.vec3(pos));
            data.put("distance_left", Values.of(pos.distanceTo(points.get(points.size() - 1))));
        }
        if (!lastHazard.isEmpty() && !data.containsKey("hazard")) {
            data.put("last_hazard", Values.of(lastHazard));
        }
    }

    /** Ponto intermediário: perto na horizontal (e na altura), ou já ultrapassado na direção do próximo. */
    private boolean reachedWaypoint(Vec3 pos, int i, boolean inWater) {
        Vec3 p = points.get(i);
        double h = horizontal(pos, p);
        double above = p.y - pos.y;
        // Um ponto acima só conta depois de subir o degrau: senão ele miraria o seguinte, 2 blocos acima, e ficaria pulando.
        if (above > (inWater ? WAYPOINT_DY : WAYPOINT_ABOVE) || -above > WAYPOINT_DY) {
            return false;
        }
        if (h < WAYPOINT_RADIUS) {
            return true;
        }
        Vec3 next = points.get(i + 1);
        double sx = next.x - p.x;
        double sz = next.z - p.z;
        double rx = pos.x - p.x;
        double rz = pos.z - p.z;
        return h < 1.2 && sx * rx + sz * rz > 0.0;
    }

    /** Último ponto: a até {@code arrive} (na horizontal, com a altura a até max(arrive, 1 m)). */
    private boolean arrived(Vec3 pos, Vec3 last) {
        double h = horizontal(pos, last);
        double dy = Math.abs(pos.y - last.y);
        return (h <= arrive && dy <= Math.max(arrive, 1.0)) || pos.distanceTo(last) <= arrive;
    }

    static double horizontal(Vec3 a, Vec3 b) {
        double dx = a.x - b.x;
        double dz = a.z - b.z;
        return Math.sqrt(dx * dx + dz * dz);
    }
}
