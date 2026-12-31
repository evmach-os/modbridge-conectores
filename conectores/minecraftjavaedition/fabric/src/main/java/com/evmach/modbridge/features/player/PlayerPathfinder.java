package com.evmach.modbridge.features.player;

import com.evmach.modbridge.core.Capabilities;
import com.evmach.modbridge.features.companion.CompanionEntities;
import com.evmach.modbridge.features.companion.CompanionEntity;
import it.unimi.dsi.fastutil.longs.Long2BooleanOpenHashMap;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import net.minecraft.core.BlockPos;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.util.Mth;
import net.minecraft.world.entity.EntitySpawnReason;
import net.minecraft.world.entity.EntityType;
import net.minecraft.world.entity.ai.attributes.AttributeInstance;
import net.minecraft.world.entity.ai.attributes.Attributes;
import net.minecraft.world.level.PathNavigationRegion;
import net.minecraft.world.level.pathfinder.BinaryHeap;
import net.minecraft.world.level.pathfinder.Node;
import net.minecraft.world.level.pathfinder.NodeEvaluator;
import net.minecraft.world.level.pathfinder.WalkNodeEvaluator;
import net.minecraft.world.phys.Vec3;

/**
 * Busca de caminho do JOGADOR (protocolo 1.7, ação {@code path}) com um "mob sonda": um parceiro
 * ({@code modbridge:companion}, 0,6 × 1,8 — o tamanho do jogador) criado e NUNCA adicionado ao mundo. Ele dá os
 * mesmos custos do parceiro (água cara, 24; lava, fogo, blocos de dano e neve fofa proibidos; mel e vizinhança de
 * fogo/dano caros) e o mesmo avaliador de nós do jogo ({@link WalkNodeEvaluator}: degraus, quedas, portas, nadar).
 * Diferença: a queda segura é a do jogador (3 blocos, sem dano).
 *
 * <p>O A* é o do jogo ({@code PathFinder}: g + h × 1,5, nós fechados, custo extra de cada tipo), mas reescrito para
 * continuar de onde parou: {@link #step} trabalha até um prazo (o servidor dá ~5 ms por tick) e o próximo tick
 * retoma. A região lida é a caixa entre o jogador e o alvo (+16 blocos), só com chunks já carregados (nada é
 * carregado); o alvo a mais de {@value #MAX_DISTANCE_LABEL} m vira "o trecho até lá" ({@code too_far}). Limites:
 * {@link #MAX_NODES} nós visitados e distância andada de até ~2,5× a reta. Sem chegar, o resultado é o caminho até o
 * nó mais perto do alvo.
 */
final class PlayerPathfinder {
    static final String MAX_DISTANCE_LABEL = "128";
    /** Nós visitados no máximo (~0,1–0,2 s de cálculo no total, espalhados por vários ticks). */
    static final int MAX_NODES = 30_000;
    /** O FUDGING do PathFinder do jogo (heurística × 1,5). */
    private static final float FUDGING = 1.5F;
    /** Margem da região lida em volta do jogador e do alvo. */
    private static final int MARGIN = 16;
    private static final int VERTICAL_MARGIN = 24;
    /** Queda segura do jogador (sem dano). */
    private static final double PLAYER_SAFE_FALL = 3.0;
    /** Chegou: o centro do nó (pés) a até isto do alvo, quando o pedido vem sem arrive_m. */
    static final double DEFAULT_ARRIVE = 1.0;

    private final ServerLevel level;
    private final CompanionEntity probe;
    private final WalkNodeEvaluator evaluator = new WalkNodeEvaluator();
    private final BinaryHeap open = new BinaryHeap();
    private final Node[] neighbors = new Node[32];
    private final Vec3 target;
    private final double arrive;
    private final boolean tooFar;
    private final float maxRange;
    private final int minX;
    private final int maxX;
    private final int minY;
    private final int maxY;
    private final int minZ;
    private final int maxZ;
    /** Chunk ({@code ChunkPos.asLong}) → carregado (lido uma vez por busca). */
    private final Long2BooleanOpenHashMap loaded = new Long2BooleanOpenHashMap();
    private Node start;
    private Node best;
    private double bestDistance = Double.MAX_VALUE;
    private Node reached;
    private int visited;
    private boolean finished;
    /** A busca acabou por limite (nós), não por falta de caminho. */
    private boolean limited;
    private boolean released;
    private long workNanos;

    private PlayerPathfinder(ServerLevel level, CompanionEntity probe, Vec3 target, double arrive, BlockPos from) {
        this.level = level;
        this.probe = probe;
        this.target = target;
        this.arrive = arrive;
        Vec3 origin = Vec3.atBottomCenterOf(from);
        double straight = origin.distanceTo(target);
        this.tooFar = straight > Capabilities.PLAYER_PATH_MAX_DISTANCE;
        // Região: a caixa jogador ↔ alvo (o alvo longe demais fica no limite, na direção dele) mais a margem.
        Vec3 aim = this.tooFar
                ? origin.add(target.subtract(origin).normalize().scale(Capabilities.PLAYER_PATH_MAX_DISTANCE))
                : target;
        int ax = Mth.floor(aim.x);
        int ay = Mth.floor(aim.y);
        int az = Mth.floor(aim.z);
        this.minX = Math.min(from.getX(), ax) - MARGIN;
        this.maxX = Math.max(from.getX(), ax) + MARGIN;
        this.minZ = Math.min(from.getZ(), az) - MARGIN;
        this.maxZ = Math.max(from.getZ(), az) + MARGIN;
        this.minY = Math.max(level.getMinY(), Math.min(from.getY(), ay) - VERTICAL_MARGIN);
        this.maxY = Math.min(level.getMinY() + level.getHeight() - 1, Math.max(from.getY(), ay) + VERTICAL_MARGIN);
        double reach = Math.min(straight, Capabilities.PLAYER_PATH_MAX_DISTANCE);
        this.maxRange = (float) Math.min(384.0, Math.max(64.0, reach * 2.5 + 32.0));
    }

    /**
     * Prepara a busca do jogador até {@code target}; null se não dá para criar a sonda (tipo do parceiro não
     * registrado). Não calcula nada ainda.
     */
    static PlayerPathfinder start(ServerLevel level, ServerPlayer player, Vec3 target, double arrive) {
        CompanionEntity probe = createProbe(level, player);
        if (probe == null) {
            return null;
        }
        PlayerPathfinder p = new PlayerPathfinder(level, probe, target, arrive, player.blockPosition());
        PathNavigationRegion region = new PathNavigationRegion(level,
                new BlockPos(p.minX, p.minY, p.minZ), new BlockPos(p.maxX, p.maxY, p.maxZ));
        // As mesmas regras de porta/nado do avaliador da navegação do parceiro.
        NodeEvaluator nav = probe.getNavigation().getNodeEvaluator();
        p.evaluator.setCanPassDoors(nav.canPassDoors());
        p.evaluator.setCanOpenDoors(nav.canOpenDoors());
        p.evaluator.setCanFloat(nav.canFloat());
        p.evaluator.setCanWalkOverFences(nav.canWalkOverFences());
        p.evaluator.prepare(region, probe);
        Node s = p.evaluator.getStart();
        if (s == null) {
            p.release();
            p.finished = true;
            return p;
        }
        s.g = 0.0F;
        s.walkedDistance = 0.0F;
        s.h = (float) p.distanceToTarget(s);
        s.f = s.h;
        p.start = s;
        p.best = s;
        p.bestDistance = s.h;
        p.open.insert(s);
        return p;
    }

    /**
     * A sonda: um parceiro do tamanho do jogador, na posição dele, NÃO adicionado ao mundo (não tica, não aparece,
     * não entra em nenhum registro). Os custos vêm do construtor do parceiro; a queda segura vira a do jogador.
     */
    static CompanionEntity createProbe(ServerLevel level, ServerPlayer player) {
        EntityType<CompanionEntity> type = CompanionEntities.type();
        if (type == null) {
            return null;
        }
        CompanionEntity probe = type.create(level, EntitySpawnReason.COMMAND);
        if (probe == null) {
            return null;
        }
        probe.snapTo(player.getX(), player.getY(), player.getZ(), player.getYRot(), 0.0F);
        // Fora do chão (pulando, caindo, voando), o avaliador procura o chão embaixo dele, como faz com um mob.
        probe.setOnGround(player.onGround());
        AttributeInstance fall = probe.getAttribute(Attributes.SAFE_FALL_DISTANCE);
        if (fall != null) {
            fall.setBaseValue(PLAYER_SAFE_FALL);
        }
        return probe;
    }

    boolean finished() {
        return this.finished;
    }

    /**
     * Avança a busca até {@code deadlineNanos} (confere o relógio a cada 16 nós); true quando terminou (chegou, a
     * fila acabou ou bateu no limite de nós).
     */
    boolean step(long deadlineNanos) {
        if (this.finished) {
            return true;
        }
        long t0 = System.nanoTime();
        try {
            while (!this.open.isEmpty()) {
                if (this.visited >= MAX_NODES) {
                    this.limited = true;
                    break;
                }
                if ((this.visited & 15) == 0 && System.nanoTime() >= deadlineNanos) {
                    return false;
                }
                Node current = this.open.pop();
                current.closed = true;
                this.visited++;
                double d = this.distanceToTarget(current);
                if (d < this.bestDistance) {
                    this.bestDistance = d;
                    this.best = current;
                }
                if (d <= this.arrive) {
                    this.reached = current;
                    break;
                }
                if (current.walkedDistance >= this.maxRange) {
                    continue;
                }
                int k = this.evaluator.getNeighbors(this.neighbors, current);
                for (int i = 0; i < k; i++) {
                    Node n = this.neighbors[i];
                    if (n == null || !this.inside(n)) {
                        continue;
                    }
                    float f = current.distanceTo(n);
                    float walked = current.walkedDistance + f;
                    float g = current.g + f + n.costMalus;
                    if (walked < this.maxRange && (!n.inOpenSet() || g < n.g)) {
                        n.walkedDistance = walked;
                        n.cameFrom = current;
                        n.g = g;
                        n.h = (float) this.distanceToTarget(n) * FUDGING;
                        if (n.inOpenSet()) {
                            this.open.changeCost(n, n.g + n.h);
                        } else {
                            n.f = n.g + n.h;
                            this.open.insert(n);
                        }
                    }
                }
            }
            this.finished = true;
            return true;
        } finally {
            this.workNanos += System.nanoTime() - t0;
        }
    }

    /** Solta o avaliador (caches de nós e de tipos). Sempre chamado no fim. */
    void release() {
        if (!this.released) {
            this.released = true;
            this.evaluator.done();
            this.open.clear();
        }
    }

    // ================================================================== resultado

    /** Caminho achado: pontos (pés, centro do bloco), se chega, por que não, e números da busca. */
    record Result(List<Vec3> points, boolean reachable, double length, boolean tooFar, boolean limited,
                  boolean noStart, BlockPos end, double remaining, int visited, double elapsedMs) {
        /** "" (chegou), "too_far", "search_limit" (nós/tempo), "no_start" ou "no_path". */
        String reason() {
            if (this.reachable) {
                return "";
            }
            if (this.noStart) {
                return "no_start";
            }
            if (this.tooFar) {
                return "too_far";
            }
            return this.limited ? "search_limit" : "no_path";
        }
    }

    /** O resultado até aqui ({@code timeLimited}: a busca foi cortada pelo prazo da resposta). */
    Result result(boolean timeLimited) {
        Node last = this.reached != null ? this.reached : this.best;
        List<Vec3> points = new ArrayList<>();
        double length = 0.0;
        BlockPos end = null;
        if (last != null) {
            List<Node> chain = new ArrayList<>();
            for (Node n = last; n != null; n = n.cameFrom) {
                chain.add(n);
            }
            Collections.reverse(chain);
            Vec3 prev = null;
            for (Node n : chain) {
                Vec3 v = center(n);
                if (prev != null) {
                    length += prev.distanceTo(v);
                }
                points.add(v);
                prev = v;
            }
            end = new BlockPos(last.x, last.y, last.z);
        }
        double remaining = last == null ? Double.NaN : center(last).distanceTo(this.target);
        return new Result(points, this.reached != null && !this.tooFar, length, this.tooFar,
                this.limited || timeLimited, this.start == null, end, remaining, this.visited,
                this.workNanos / 1_000_000.0);
    }

    // ================================================================== internos

    private static Vec3 center(Node n) {
        return new Vec3(n.x + 0.5, n.y, n.z + 0.5);
    }

    private double distanceToTarget(Node n) {
        double dx = n.x + 0.5 - this.target.x;
        double dy = n.y - this.target.y;
        double dz = n.z + 0.5 - this.target.z;
        return Math.sqrt(dx * dx + dy * dy + dz * dz);
    }

    /** Dentro da região lida e num chunk já carregado (nada é carregado pela busca). */
    private boolean inside(Node n) {
        if (n.x < this.minX || n.x > this.maxX || n.z < this.minZ || n.z > this.maxZ || n.y < this.minY
                || n.y > this.maxY) {
            return false;
        }
        long key = (long) (n.x >> 4) & 0xFFFFFFFFL | ((long) (n.z >> 4) & 0xFFFFFFFFL) << 32;
        if (this.loaded.containsKey(key)) {
            return this.loaded.get(key);
        }
        boolean ok = this.level.getChunkSource().getChunkNow(n.x >> 4, n.z >> 4) != null;
        this.loaded.put(key, ok);
        return ok;
    }
}
