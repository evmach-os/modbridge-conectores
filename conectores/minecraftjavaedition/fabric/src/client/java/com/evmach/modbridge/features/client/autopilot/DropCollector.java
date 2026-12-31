package com.evmach.modbridge.features.client.autopilot;

import java.util.HashSet;
import java.util.List;
import java.util.Set;

import net.minecraft.world.entity.item.ItemEntity;
import net.minecraft.world.phys.AABB;
import net.minecraft.world.phys.Vec3;

/**
 * Anda por cima dos itens no chão perto de um centro, um por vez, o mais perto do jogador primeiro (usado pelo
 * {@code collect} e pelo {@code mine_block} com {@code collect}). Pega pelo pickup do próprio jogo (o servidor dá o
 * item a quem encosta). Um item que não dá para alcançar (travou ~3 s, perigo no caminho, ficou parado em cima dele
 * sem pegar — inventário cheio — ou passou do tempo por item) é pulado.
 */
final class DropCollector {
    /** Tempo máximo por item (ticks). */
    private static final int ITEM_TICKS = 20 * 12;
    /** Em cima do item (m) sem pegar por este tempo (ticks) → pula (inventário cheio, por exemplo). */
    private static final double ON_ITEM = 0.6;
    private static final int ON_ITEM_TICKS = 40;
    /** Perigo no caminho por este tempo (ticks) → pula o item. */
    private static final int HAZARD_TICKS = 10;

    private final Vec3 center;
    private final double radius;
    private final Set<Integer> skipped = new HashSet<>();
    private final Steering.StuckWatch stuck = new Steering.StuckWatch();

    private ItemEntity target;
    private int targetTicks;
    private int onItemTicks;
    private int hazardTicks;
    private int found;
    private int done;

    DropCollector(Vec3 center, double radius) {
        this.center = center;
        this.radius = radius;
    }

    /** Itens no raio agora (vivos e não pulados). */
    List<ItemEntity> candidates(Pilot pilot) {
        AABB box = new AABB(center.x - radius, center.y - radius, center.z - radius,
                center.x + radius, center.y + radius, center.z + radius);
        double r2 = radius * radius;
        return pilot.level.getEntitiesOfClass(ItemEntity.class, box,
                e -> e.isAlive() && !skipped.contains(e.getId()) && e.position().distanceToSqr(center) <= r2);
    }

    /** Um tick. true = acabou (não há mais o que pegar). */
    boolean tick(Pilot pilot) {
        if (target != null && (!target.isAlive() || target.isRemoved())) {
            done++;
            target = null;
        }
        if (target != null && ++targetTicks > ITEM_TICKS) {
            skip();
        }
        if (target == null) {
            target = nearest(pilot);
            targetTicks = 0;
            onItemTicks = 0;
            hazardTicks = 0;
            stuck.reset();
            if (target == null) {
                pilot.controls.halt();
                return true;
            }
            found++;
        }
        Vec3 pos = pilot.player.position();
        Vec3 item = target.position();
        pilot.aim.lookAt(pilot.player, item, -60.0F, 60.0F);
        double h = WalkTask.horizontal(pos, item);
        if (h < ON_ITEM && Math.abs(pos.y - item.y) < 1.0) {
            // Em cima: espera o pickup (o item pode ainda estar com o tempo de espera do drop).
            pilot.controls.halt();
            if (!target.hasPickUpDelay() && ++onItemTicks > ON_ITEM_TICKS) {
                skip();
            }
            return false;
        }
        String hazard = Steering.drive(pilot.controls, pilot.player, pilot.level, item, false, 0.0);
        if (hazard != null) {
            if (++hazardTicks >= HAZARD_TICKS) {
                skip();
            }
            return false;
        }
        hazardTicks = 0;
        if (stuck.update(0, pos.distanceTo(item))) {
            skip();
        } else if (stuck.wantsHop()) {
            Steering.hop(pilot.controls);
        }
        return false;
    }

    private void skip() {
        if (target != null) {
            skipped.add(target.getId());
            target = null;
        }
    }

    private ItemEntity nearest(Pilot pilot) {
        ItemEntity best = null;
        double bestD = Double.MAX_VALUE;
        Vec3 pos = pilot.player.position();
        for (ItemEntity e : candidates(pilot)) {
            double d = e.position().distanceToSqr(pos);
            if (d < bestD) {
                bestD = d;
                best = e;
            }
        }
        return best;
    }

    /** Itens que ele foi buscar (inclusive os pulados). */
    int found() {
        return found;
    }

    /** Itens que sumiram do chão com ele indo até lá (normalmente: pegos). */
    int done() {
        return done;
    }

    int skipped() {
        return skipped.size();
    }

    /** Item atual (para o andamento), ou null. */
    ItemEntity target() {
        return target;
    }
}
