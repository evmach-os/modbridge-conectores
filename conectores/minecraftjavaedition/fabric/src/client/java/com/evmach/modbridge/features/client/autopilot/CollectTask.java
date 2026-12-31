package com.evmach.modbridge.features.client.autopilot;

import java.util.Map;

import com.evmach.modbridge.core.Values;
import com.evmach.modbridge.protocol.v1.Value;
import com.evmach.modbridge.server.ItemKinds;

import net.minecraft.world.entity.item.ItemEntity;

/**
 * {@code collect}: anda até os itens no chão a até {@code radius_m} de onde o jogador estava, um por vez, o mais perto
 * primeiro ({@link DropCollector}). Termina com sucesso quando não sobra item alcançável no raio e ao menos um foi
 * pego; senão {@code nothing_found} (nenhum item no raio), {@code inventory_full} ou {@code unreachable} (havia itens,
 * mas nenhum foi pego). Fim com {@code items} (o que entrou no inventário, "id xN"), {@code collected} (itens pegos),
 * {@code found} e {@code skipped}.
 */
final class CollectTask extends AutopilotTask {
    static final double DEFAULT_RADIUS = 8.0;
    static final double MAX_RADIUS = 24.0;
    /** Limite total (ticks; 3 min). */
    private static final int MAX_TICKS = 20 * 180;

    private final double radius;
    private DropCollector collector;
    private Map<String, Integer> before;
    private int ticks;
    private int initial;

    CollectTask(long requestId, double radiusM) {
        super("collect", requestId);
        this.radius = radiusM > 0.0 ? Math.min(radiusM, MAX_RADIUS) : DEFAULT_RADIUS;
    }

    @Override
    Outcome begin(Pilot pilot) {
        collector = new DropCollector(pilot.player.position(), radius);
        before = pilot.countItems();
        initial = collector.candidates(pilot).size();
        return null;
    }

    @Override
    void describeStart(Map<String, Value> data) {
        data.put("radius_m", Values.of(radius));
        data.put("found", Values.of(initial));
    }

    @Override
    Outcome tick(Pilot pilot) {
        if (++ticks > MAX_TICKS) {
            return Outcome.fail("timeout");
        }
        if (collector.tick(pilot)) {
            if (collector.found() == 0) {
                return Outcome.fail("nothing_found");
            }
            if (collector.done() == 0) {
                return Outcome.fail(pilot.player.getInventory().getFreeSlot() < 0 ? "inventory_full" : "unreachable");
            }
            return Outcome.ok();
        }
        ItemEntity target = collector.target();
        if (target != null) {
            int n = Math.max(initial, collector.found());
            pilot.progress(this, "coletando", ItemKinds.id(target.getItem()) + " x" + target.getItem().getCount(),
                    n == 0 ? 0.0 : (double) (collector.found() - 1) / n, 1000L,
                    Map.of("item", Values.of(ItemKinds.id(target.getItem()))));
        }
        return null;
    }

    @Override
    void describeEnd(Pilot pilot, Map<String, Value> data) {
        data.put("radius_m", Values.of(radius));
        if (collector != null) {
            data.put("found", Values.of(Math.max(initial, collector.found())));
            data.put("collected", Values.of(collector.done()));
            data.put("skipped", Values.of(collector.skipped()));
        }
        if (pilot.player != null) {
            data.put("items", Values.ofStrings(pilot.gainedSince(before)));
        }
    }
}
