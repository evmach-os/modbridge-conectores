package com.evmach.modbridge.features.client.autopilot;

import java.util.ArrayList;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

import com.evmach.modbridge.client.mixin.MultiPlayerGameModeAccessor;
import com.evmach.modbridge.core.Values;
import com.evmach.modbridge.protocol.v1.Value;
import com.evmach.modbridge.server.ItemKinds;

import net.minecraft.client.Minecraft;
import net.minecraft.client.multiplayer.ClientLevel;
import net.minecraft.client.player.LocalPlayer;
import net.minecraft.core.BlockPos;
import net.minecraft.world.entity.player.Inventory;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.phys.Vec3;

/**
 * O que as ações do piloto usam a cada tick: o jogo (jogador, mundo, modo de jogo), as teclas, a mira e os atalhos
 * comuns (alcance, barra de atalhos, contagem do inventário, andamento). Um por cliente, renovado no começo de cada
 * tick.
 */
final class Pilot {
    /** Alcance de quebrar/colocar do piloto (m, dos olhos até o ponto mais perto do bloco). */
    static final double REACH = com.evmach.modbridge.core.Capabilities.PLAYER_AUTOPILOT_REACH;

    final PilotControls controls = new PilotControls();
    final PilotAim aim = new PilotAim();

    Minecraft minecraft;
    LocalPlayer player;
    ClientLevel level;

    private String lastStep = "";
    private long lastProgressNanos;

    void refresh(Minecraft minecraft) {
        this.minecraft = minecraft;
        this.player = minecraft.player;
        this.level = minecraft.level;
    }

    // ---------------------------------------------------------------- andamento

    /** Nova ação: o próximo {@link #progress} sempre sai. */
    void resetProgress() {
        lastStep = "";
        lastProgressNanos = 0L;
    }

    /**
     * {@code player.task_progress}: sai na mudança de etapa e, na mesma etapa, no máximo a cada
     * {@code minIntervalMs} (0 = só na mudança de etapa).
     */
    void progress(AutopilotTask task, String step, String detail, double progress, long minIntervalMs,
            Map<String, Value> extra) {
        long now = System.nanoTime();
        boolean changed = !step.equals(lastStep);
        if (!changed && (minIntervalMs <= 0L || now - lastProgressNanos < minIntervalMs * 1_000_000L)) {
            return;
        }
        lastStep = step;
        lastProgressNanos = now;
        Map<String, Value> data = new LinkedHashMap<>();
        data.put("action", Values.of(task.action));
        data.put("step", Values.of(step));
        data.put("detail", Values.of(detail));
        if (progress >= 0.0) {
            data.put("progress", Values.of(Math.min(1.0, progress)));
        }
        data.put("request_id", Values.of(task.requestId));
        if (extra != null) {
            data.putAll(extra);
        }
        PilotEvents.queue(minecraft, PilotEvents.TASK_PROGRESS, data);
    }

    // ---------------------------------------------------------------- geometria

    /** Distância dos olhos até o ponto mais perto do cubo do bloco (a conta do alcance do vanilla). */
    double reachTo(BlockPos pos) {
        Vec3 eye = player.getEyePosition();
        double x = clamp(eye.x, pos.getX(), pos.getX() + 1.0);
        double y = clamp(eye.y, pos.getY(), pos.getY() + 1.0);
        double z = clamp(eye.z, pos.getZ(), pos.getZ() + 1.0);
        return eye.distanceTo(new Vec3(x, y, z));
    }

    static double clamp(double v, double min, double max) {
        return v < min ? min : (v > max ? max : v);
    }

    // ---------------------------------------------------------------- barra e inventário

    /** Seleciona o slot da barra (0-8) como as teclas 1 a 9 e avisa o servidor na hora. */
    void select(int slot) {
        Inventory inventory = player.getInventory();
        if (inventory.getSelectedSlot() != slot) {
            inventory.setSelectedSlot(slot);
        }
        if (minecraft.gameMode != null) {
            ((MultiPlayerGameModeAccessor) minecraft.gameMode).modbridge$ensureHasSentCarriedItem();
        }
    }

    /** Quantidade de cada item no inventário (barra, mochila e mão secundária). */
    Map<String, Integer> countItems() {
        Map<String, Integer> counts = new HashMap<>();
        Inventory inventory = player.getInventory();
        for (int slot = 0; slot < Inventory.INVENTORY_SIZE; slot++) {
            add(counts, inventory.getItem(slot));
        }
        add(counts, player.getOffhandItem());
        return counts;
    }

    private static void add(Map<String, Integer> counts, ItemStack stack) {
        if (stack != null && !stack.isEmpty()) {
            counts.merge(ItemKinds.id(stack), stack.getCount(), Integer::sum);
        }
    }

    /** O que entrou no inventário desde {@code before}: "id xN" por item. */
    List<String> gainedSince(Map<String, Integer> before) {
        List<String> out = new ArrayList<>();
        if (before == null || player == null) {
            return out;
        }
        for (Map.Entry<String, Integer> e : countItems().entrySet()) {
            int gained = e.getValue() - before.getOrDefault(e.getKey(), 0);
            if (gained > 0) {
                out.add(e.getKey() + " x" + gained);
            }
        }
        out.sort(null);
        return out;
    }

    // ---------------------------------------------------------------- valores

    static Value vec3(Vec3 v) {
        return Values.of(com.evmach.modbridge.protocol.v1.Vec3.newBuilder().setX(v.x).setY(v.y).setZ(v.z).build());
    }

    static Value blockPos(BlockPos pos) {
        return Values.of(com.evmach.modbridge.protocol.v1.Vec3.newBuilder()
                .setX(pos.getX()).setY(pos.getY()).setZ(pos.getZ()).build());
    }
}
