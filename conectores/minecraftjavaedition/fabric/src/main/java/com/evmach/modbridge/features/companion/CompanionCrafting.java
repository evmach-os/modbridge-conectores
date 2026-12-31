package com.evmach.modbridge.features.companion;

import com.evmach.modbridge.core.Log;
import java.util.ArrayList;
import java.util.Comparator;
import java.util.HashMap;
import java.util.HashSet;
import java.util.IdentityHashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.Set;
import net.minecraft.core.Holder;
import net.minecraft.core.NonNullList;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.SimpleContainer;
import net.minecraft.world.entity.EquipmentSlot;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.crafting.CraftingInput;
import net.minecraft.world.item.crafting.CraftingRecipe;
import net.minecraft.world.item.crafting.Ingredient;
import net.minecraft.world.item.crafting.Recipe;
import net.minecraft.world.item.crafting.RecipeHolder;
import net.minecraft.world.item.crafting.RecipeManager;
import net.minecraft.world.item.crafting.ShapedRecipe;
import net.minecraft.world.item.crafting.ShapelessRecipe;

/**
 * Receitas de bancada do jogo (com forma e sem forma) para o parceiro (protocolo 1.6): índice por item de
 * resultado, plano com sub-fabricação (ex.: picareta de madeira ← gravetos ← tábuas ← troncos) num inventário
 * virtual, com a lista do que falta ("id xN") quando não dá, e a fabricação real de uma receita com o que ele
 * carrega (mochila e mãos). Receitas 3x3 (largura ou altura 3, ou mais de 4 ingredientes) exigem a mesa.
 *
 * <p><b>Desempenho</b> (nada aqui pode travar o servidor): o índice é montado ao abrir o servidor (e de novo depois
 * de um {@code /reload}) em pedaços de ~2 ms por tick ({@link #tickIndex}); as tarefas esperam alguns ticks por ele
 * ({@link #ready}) em vez de montá-lo de uma vez. Cada receita guarda os ingredientes distintos já abertos
 * ({@link Need}); as conversões (barra ↔ bloco) usam um memo por item. O planejador memoriza {@code produce} por
 * (item, quantidade, estado), tenta num ingrediente de tag só os tipos que ele já sabe fazer com o que tem (até
 * {@link #MAX_OPTIONS}) mais um (o primeiro com receita) e para em {@link #MAX_NODES} nós ou
 * {@link #PLAN_BUDGET_NANOS}: passou disso, o plano desiste com o próprio pedido em {@code missing}.
 */
public final class CompanionCrafting {
    /** Profundidade máxima de sub-fabricação (alvo → gravetos → tábuas → troncos). */
    private static final int MAX_DEPTH = 4;
    /** Limite de nós (produce/consume) de um plano. */
    static final int MAX_NODES = 2_000;
    /** Limite de tempo de um plano (os reais — picareta, tochas, mesa — usam poucas dezenas de nós). */
    private static final long PLAN_BUDGET_NANOS = 4_000_000L;
    /** Tipos de um ingrediente de tag tentados por já serem possíveis com o que ele tem (além do primeiro com receita). */
    private static final int MAX_OPTIONS = 3;
    /** Fatia de montagem do índice por tick do servidor. */
    private static final long INDEX_SLICE_NANOS = 2_000_000L;
    /** Fatia extra quando uma tarefa está esperando o índice. */
    private static final long INDEX_TASK_SLICE_NANOS = 1_000_000L;
    private static final int NO_LOCATION = Integer.MIN_VALUE;
    private static final int LOC_MAIN = -1;
    private static final int LOC_OFF = -2;

    /** Um ingrediente distinto da receita: os itens que servem (na ordem do jogo, sem repetição) e quantos por vez. */
    record Need(Ingredient ingredient, List<Item> items, int count) {
    }

    /**
     * Receita já aberta: grade (linha a linha, {@code width x height}), ingredientes distintos, resultado e se precisa
     * da mesa. {@code conversion}: "descompactar/compactar" (barra ↔ bloco, carvão ↔ bloco de carvão), que só vale
     * quando é o próprio pedido, nunca como passo intermediário.
     */
    record Entry(CraftingRecipe recipe, int width, int height, List<Optional<Ingredient>> slots, List<Need> needs,
                 Item result, int resultCount, boolean needsTable, boolean conversion) {
        Entry asConversion() {
            return new Entry(this.recipe, this.width, this.height, this.slots, this.needs, this.result,
                    this.resultCount, this.needsTable, true);
        }
    }

    record Step(Entry recipe, int times) {
    }

    /** Plano: passos na ordem e o que falta ("id" -> quantidade; vazio = dá para fabricar). */
    record Plan(List<Step> steps, Map<String, Integer> missing) {
        boolean ok() {
            return this.missing.isEmpty();
        }

        boolean needsTable() {
            for (Step s : this.steps) {
                if (s.recipe().needsTable()) {
                    return true;
                }
            }
            return false;
        }
    }

    /** Ordem das receitas de um item: as normais antes das conversões, 2x2 antes da mesa, menos ingredientes antes. */
    private static final Comparator<Entry> ORDER = Comparator.comparing(Entry::conversion)
            .thenComparing(Entry::needsTable)
            .thenComparingInt(e -> e.needs().size());

    /** Índice pronto: todas as receitas por item de resultado e só as "normais" (sem conversões). */
    private record Index(RecipeManager manager, Map<Item, List<Entry>> all, Map<Item, List<Entry>> normal) {
    }

    /** Índice pronto (null = nenhum). Só a thread do servidor mexe nele. */
    private static Index index;
    /** Montagem em andamento (null = nenhuma). */
    private static Build building;

    private CompanionCrafting() {
    }

    // ================================================================== índice

    /**
     * A cada tick do servidor (pelo {@code Features}): monta o índice — ao abrir o servidor e de novo depois de um
     * {@code /reload} (outro RecipeManager) — em pedaços de ~2 ms. Pronto, custa uma comparação.
     */
    public static synchronized void tickIndex(MinecraftServer server) {
        RecipeManager manager = server.getRecipeManager();
        if (manager == null || (index != null && index.manager() == manager)) {
            return;
        }
        ServerLevel level = server.overworld();
        if (level != null) {
            advance(manager, level, INDEX_SLICE_NANOS);
        }
    }

    /** Servidor parou: solta o índice (o próximo mundo monta o dele). */
    public static synchronized void clearIndex() {
        index = null;
        building = null;
    }

    /**
     * O índice está pronto? Se não, avança mais um pedaço (~1 ms) e responde se terminou. As tarefas chamam isto e,
     * com false, esperam o próximo tick (nunca montam tudo de uma vez).
     */
    static synchronized boolean ready(ServerLevel level) {
        RecipeManager manager = level.recipeAccess();
        if (index != null && index.manager() == manager) {
            return true;
        }
        return advance(manager, level, INDEX_TASK_SLICE_NANOS);
    }

    /**
     * Receitas de bancada que fabricam o item (vazio se nenhuma). Se o índice ainda não estiver pronto (comando que
     * chega no primeiro segundo do servidor ou logo após um /reload), termina a montagem aqui — medido no log.
     */
    static synchronized List<Entry> recipesFor(ServerLevel level, Item item) {
        return current(level).all().getOrDefault(item, List.of());
    }

    /** O índice do RecipeManager atual, terminando a montagem se preciso (caso raro, medido). */
    private static synchronized Index current(ServerLevel level) {
        RecipeManager manager = level.recipeAccess();
        if (index == null || index.manager() != manager) {
            long t0 = CompanionPerf.start();
            advance(manager, level, 0L);
            CompanionPerf.end("receitas.indice.sincrono", t0);
        }
        return index;
    }

    /** Avança a montagem por até {@code budgetNanos} (0 = até o fim); true se o índice ficou pronto. */
    private static boolean advance(RecipeManager manager, ServerLevel level, long budgetNanos) {
        if (index != null && index.manager() == manager) {
            return true;
        }
        if (building == null || building.manager != manager) {
            building = new Build(manager, level);
        }
        Build b = building;
        long t0 = System.nanoTime();
        boolean done = b.advance(t0, budgetNanos);
        b.spentNanos += System.nanoTime() - t0;
        b.slices++;
        CompanionPerf.end("receitas.indice.fatia", t0);
        if (!done) {
            return false;
        }
        index = new Index(manager, b.all, b.normal);
        building = null;
        Log.info("Parceiro: índice de receitas pronto ({} receitas de bancada, {} itens) em {} ms de trabalho, {} pedaço(s)",
                b.recipes, b.all.size(), b.spentNanos / 1_000_000L, b.slices);
        return true;
    }

    /**
     * Montagem do índice em pedaços (thread do servidor): 1) abre cada receita com forma/sem forma; 2) junta, por
     * item, os ingredientes únicos das receitas dele (memo das conversões); 3) marca as conversões e ordena, item a
     * item.
     */
    private static final class Build {
        final RecipeManager manager;
        final ServerLevel level;
        final List<RecipeHolder<?>> holders;
        int cursor;
        final Map<Item, List<Entry>> opened = new IdentityHashMap<>();
        /** Por item X: o ingrediente das receitas de X com um só ingrediente distinto (X ← só aquilo). */
        Map<Item, List<Ingredient>> single;
        List<Item> keys;
        int keyCursor;
        final Map<Item, List<Entry>> all = new IdentityHashMap<>();
        final Map<Item, List<Entry>> normal = new IdentityHashMap<>();
        int recipes;
        long spentNanos;
        int slices;

        Build(RecipeManager manager, ServerLevel level) {
            this.manager = manager;
            this.level = level;
            this.holders = new ArrayList<>(manager.getRecipes());
        }

        private static boolean over(long start, long budget) {
            return budget > 0L && System.nanoTime() - start > budget;
        }

        /** Trabalha até o orçamento ({@code budget} 0 = sem limite); true quando terminou. */
        boolean advance(long start, long budget) {
            int n = 0;
            while (this.cursor < this.holders.size()) {
                Entry e = openHolder(this.level, this.holders.get(this.cursor++));
                if (e != null) {
                    this.opened.computeIfAbsent(e.result(), k -> new ArrayList<>()).add(e);
                    this.recipes++;
                }
                if ((++n & 7) == 0 && over(start, budget)) {
                    return false;
                }
            }
            if (this.single == null) {
                Map<Item, List<Ingredient>> s = new IdentityHashMap<>();
                for (Map.Entry<Item, List<Entry>> kv : this.opened.entrySet()) {
                    for (Entry e : kv.getValue()) {
                        if (e.needs().size() == 1) {
                            s.computeIfAbsent(kv.getKey(), k -> new ArrayList<>()).add(e.needs().get(0).ingredient());
                        }
                    }
                }
                this.single = s;
                this.keys = new ArrayList<>(this.opened.keySet());
                if (over(start, budget)) {
                    return false;
                }
            }
            while (this.keyCursor < this.keys.size()) {
                Item item = this.keys.get(this.keyCursor++);
                List<Entry> list = new ArrayList<>();
                List<Entry> plain = new ArrayList<>();
                for (Entry e : this.opened.get(item)) {
                    Entry marked = isConversion(e, this.single) ? e.asConversion() : e;
                    list.add(marked);
                    if (!marked.conversion()) {
                        plain.add(marked);
                    }
                }
                list.sort(ORDER);
                plain.sort(ORDER);
                this.all.put(item, List.copyOf(list));
                if (!plain.isEmpty()) {
                    this.normal.put(item, List.copyOf(plain));
                }
                if ((++n & 15) == 0 && over(start, budget)) {
                    return false;
                }
            }
            return true;
        }
    }

    /** Abre uma receita de bancada com forma ou sem forma (null para as outras e para receitas estranhas de mod). */
    private static Entry openHolder(ServerLevel level, RecipeHolder<?> holder) {
        Recipe<?> r = holder.value();
        try {
            if (r instanceof ShapedRecipe shaped) {
                return open(level, shaped, shaped.getWidth(), shaped.getHeight(), shaped.getIngredients(),
                        shaped.getWidth() > 2 || shaped.getHeight() > 2);
            }
            if (r instanceof ShapelessRecipe shapeless) {
                List<Ingredient> ings = shapeless.placementInfo().ingredients();
                if (!ings.isEmpty() && ings.size() <= 9) {
                    int width = ings.size() <= 4 ? 2 : 3;
                    int height = (ings.size() + width - 1) / width;
                    List<Optional<Ingredient>> slots = new ArrayList<>();
                    for (int i = 0; i < width * height; i++) {
                        slots.add(i < ings.size() ? Optional.of(ings.get(i)) : Optional.empty());
                    }
                    return open(level, shapeless, width, height, slots, ings.size() > 4);
                }
            }
        } catch (RuntimeException ignored) {
            // receita estranha (de mod): ignora
        }
        return null;
    }

    /** Abre a receita testando-a com o primeiro item de cada ingrediente (dá o resultado e a quantidade). */
    private static Entry open(ServerLevel level, CraftingRecipe recipe, int width, int height,
                              List<Optional<Ingredient>> slots, boolean needsTable) {
        if (slots.size() != width * height) {
            return null;
        }
        List<ItemStack> probe = new ArrayList<>(slots.size());
        for (Optional<Ingredient> slot : slots) {
            if (slot.isEmpty()) {
                probe.add(ItemStack.EMPTY);
                continue;
            }
            Optional<Holder<Item>> first = slot.get().items().findFirst();
            if (first.isEmpty()) {
                return null;
            }
            probe.add(new ItemStack(first.get()));
        }
        CraftingInput input = CraftingInput.of(width, height, probe);
        if (!recipe.matches(input, level)) {
            return null;
        }
        ItemStack result = recipe.assemble(input);
        if (result.isEmpty()) {
            return null;
        }
        return new Entry(recipe, width, height, List.copyOf(slots), needsOf(slots), result.getItem(), result.getCount(),
                needsTable, false);
    }

    /** Ingredientes distintos da grade com a quantidade por fabricação, na ordem, já com a lista de itens aberta. */
    private static List<Need> needsOf(List<Optional<Ingredient>> slots) {
        Map<Ingredient, Integer> counts = new LinkedHashMap<>();
        for (Optional<Ingredient> slot : slots) {
            slot.ifPresent(ing -> counts.merge(ing, 1, Integer::sum));
        }
        List<Need> out = new ArrayList<>(counts.size());
        for (Map.Entry<Ingredient, Integer> kv : counts.entrySet()) {
            List<Item> items = kv.getKey().items().map(Holder::value).distinct().toList();
            out.add(new Need(kv.getKey(), items, kv.getValue()));
        }
        return List.copyOf(out);
    }

    /**
     * Conversão: a receita tem um só ingrediente e o resultado volta a ser esse ingrediente por outra receita de um
     * só ingrediente (barra ↔ bloco). Usa o memo por item {@code single} (antes: abria a grade de cada receita de
     * volta, para cada item do ingrediente, em cada receita do jogo).
     */
    private static boolean isConversion(Entry e, Map<Item, List<Ingredient>> single) {
        if (e.needs().size() != 1) {
            return false;
        }
        Holder<Item> result = e.result().builtInRegistryHolder();
        for (Item h : e.needs().get(0).items()) {
            for (Ingredient back : single.getOrDefault(h, List.of())) {
                if (back.acceptsItem(result)) {
                    return true;
                }
            }
        }
        return false;
    }

    // ================================================================== plano

    /**
     * Plano para ter {@code count} unidades de {@code item} a partir de {@code inventory} (que não é alterado).
     * {@code withTable}: inclui fabricar uma mesa de trabalho (fica no inventário: é colocada e recolhida). Passou de
     * {@link #MAX_NODES} nós ou {@link #PLAN_BUDGET_NANOS}: desiste, com o próprio pedido em {@code missing}.
     */
    static Plan plan(ServerLevel level, Map<Item, Integer> inventory, Item item, int count, boolean withTable) {
        long t0 = CompanionPerf.start();
        Search search = new Search(current(level));
        Planner p = new Planner(search, new HashMap<>(inventory));
        boolean ok = true;
        if (withTable) {
            ok = p.produce(Items.CRAFTING_TABLE, 1, 1);
        }
        int before = p.inv.getOrDefault(item, 0);
        ok &= p.produce(item, before + count, 0);
        Plan out;
        if (search.exhausted) {
            Log.infoRateLimited("companion.plan.limit", 60_000L,
                    "Parceiro: plano para {} x{} passou do limite ({} nós, {} ms): desisti", CompanionWork.id(item),
                    count, search.nodes, (System.nanoTime() - search.start) / 1_000_000L);
            Map<String, Integer> missing = new LinkedHashMap<>();
            missing.put(CompanionWork.id(item), count);
            out = new Plan(List.of(), missing);
        } else {
            out = new Plan(List.copyOf(p.steps), ok ? Map.of() : p.missing);
        }
        CompanionPerf.end("plano", t0);
        return out;
    }

    /** Estado comum de um plano: índice, memo de {@code produce}, nós visitados e prazo. */
    private static final class Search {
        final Index index;
        final long start = System.nanoTime();
        final Map<MemoKey, Memo> memo = new HashMap<>();
        int nodes;
        boolean exhausted;

        Search(Index index) {
            this.index = index;
        }

        List<Entry> all(Item item) {
            return this.index.all().getOrDefault(item, List.of());
        }

        List<Entry> normal(Item item) {
            return this.index.normal().getOrDefault(item, List.of());
        }

        /** Conta um nó; true se o plano passou do limite (nós ou tempo) — daí em diante tudo falha na hora. */
        boolean spend() {
            if (this.exhausted) {
                return true;
            }
            this.nodes++;
            if (this.nodes > MAX_NODES || ((this.nodes & 31) == 0 && System.nanoTime() - this.start > PLAN_BUDGET_NANOS)) {
                this.exhausted = true;
            }
            return this.exhausted;
        }
    }

    /** Chave do memo: o mesmo pedido a partir do mesmo estado (inventário virtual e cadeia em fabricação). */
    private record MemoKey(Item item, int count, int depth, Map<Item, Integer> inv, Set<Item> producing) {
    }

    /** O efeito de um {@code produce}: se deu, o inventário depois e os passos e faltas acrescentados. */
    private record Memo(boolean ok, Map<Item, Integer> invAfter, List<Step> steps, Map<String, Integer> missing) {
    }

    /** Cópia do inventário só com o que tem quantidade (0 e ausente são o mesmo estado). */
    private static Map<Item, Integer> positive(Map<Item, Integer> inv) {
        Map<Item, Integer> out = new HashMap<>();
        for (Map.Entry<Item, Integer> kv : inv.entrySet()) {
            if (kv.getValue() > 0) {
                out.put(kv.getKey(), kv.getValue());
            }
        }
        return out;
    }

    /** O que {@code after} tem a mais que {@code before} (faltas acrescentadas). */
    private static Map<String, Integer> delta(Map<String, Integer> after, Map<String, Integer> before) {
        Map<String, Integer> out = new LinkedHashMap<>();
        for (Map.Entry<String, Integer> kv : after.entrySet()) {
            int d = kv.getValue() - before.getOrDefault(kv.getKey(), 0);
            if (d > 0) {
                out.put(kv.getKey(), d);
            }
        }
        return out;
    }

    private static final class Planner {
        final Search search;
        Map<Item, Integer> inv;
        List<Step> steps;
        Map<String, Integer> missing;
        Set<Item> producing;

        Planner(Search search, Map<Item, Integer> inv) {
            this.search = search;
            this.inv = inv;
            this.steps = new ArrayList<>();
            this.missing = new LinkedHashMap<>();
            this.producing = new HashSet<>();
        }

        Planner copy() {
            Planner c = new Planner(this.search, new HashMap<>(this.inv));
            c.steps = new ArrayList<>(this.steps);
            c.missing = new LinkedHashMap<>(this.missing);
            c.producing = new HashSet<>(this.producing);
            return c;
        }

        void adopt(Planner o) {
            this.inv = o.inv;
            this.steps = o.steps;
            this.missing = o.missing;
            this.producing = o.producing;
        }

        int missingTotal() {
            int n = 0;
            for (int v : this.missing.values()) {
                n += v;
            }
            return n;
        }

        /** Garante {@code count} unidades de {@code item} no inventário virtual, fabricando o que faltar. */
        boolean produce(Item item, int count, int depth) {
            int have = this.inv.getOrDefault(item, 0);
            if (have >= count) {
                return true;
            }
            int need = count - have;
            List<Entry> tries = depth == 0 ? this.search.all(item) : this.search.normal(item);
            if (tries.isEmpty() || depth > MAX_DEPTH || this.producing.contains(item) || this.search.spend()) {
                this.missing.merge(CompanionWork.id(item), need, Integer::sum);
                return false;
            }
            MemoKey key = new MemoKey(item, count, depth, positive(this.inv), Set.copyOf(this.producing));
            Memo hit = this.search.memo.get(key);
            if (hit != null) {
                this.inv = new HashMap<>(hit.invAfter());
                this.steps.addAll(hit.steps());
                hit.missing().forEach((k, v) -> this.missing.merge(k, v, Integer::sum));
                return hit.ok();
            }
            int stepsBefore = this.steps.size();
            Map<String, Integer> missingBefore = new HashMap<>(this.missing);
            boolean ok = this.produceFresh(item, need, depth, tries);
            if (!this.search.exhausted) {
                this.search.memo.put(key, new Memo(ok, positive(this.inv),
                        List.copyOf(this.steps.subList(stepsBefore, this.steps.size())),
                        delta(this.missing, missingBefore)));
            }
            return ok;
        }

        private boolean produceFresh(Item item, int need, int depth, List<Entry> tries) {
            // As receitas que ele já consegue (tem de tudo um pouco) primeiro; a ordem do índice no resto.
            List<Entry> ordered = new ArrayList<>(tries.size());
            List<Entry> later = new ArrayList<>();
            for (Entry e : tries) {
                (this.directlyPossible(e) ? ordered : later).add(e);
            }
            ordered.addAll(later);
            Planner best = null;
            for (Entry r : ordered) {
                Planner t = this.copy();
                t.producing.add(item);
                int times = (need + r.resultCount() - 1) / r.resultCount();
                boolean ok = t.apply(r, times, depth);
                t.producing.remove(item);
                if (ok) {
                    this.adopt(t);
                    return true;
                }
                if (best == null || t.missingTotal() < best.missingTotal()) {
                    best = t;
                }
                if (this.search.exhausted) {
                    break;
                }
            }
            if (this.search.normal(item).isEmpty() || best == null) {
                // Só conversões (carvão, barras): o que falta é o próprio item.
                this.missing.merge(CompanionWork.id(item), need, Integer::sum);
            } else {
                this.adopt(best);
            }
            return false;
        }

        /** Tem pelo menos um item de cada ingrediente (receita promissora: tentar primeiro). */
        boolean directlyPossible(Entry e) {
            for (Need n : e.needs()) {
                if (!this.hasAny(n)) {
                    return false;
                }
            }
            return true;
        }

        private boolean hasAny(Need n) {
            for (Item it : n.items()) {
                if (this.inv.getOrDefault(it, 0) > 0) {
                    return true;
                }
            }
            return false;
        }

        boolean apply(Entry r, int times, int depth) {
            boolean ok = true;
            for (Need need : r.needs()) {
                ok &= this.consume(need, need.count() * times, depth);
            }
            if (!ok) {
                return false;
            }
            this.inv.merge(r.result(), r.resultCount() * times, Integer::sum);
            this.steps.add(new Step(r, times));
            return true;
        }

        /**
         * Tira {@code n} itens que servem no ingrediente; o que faltar tenta fabricar: os tipos que ele já sabe fazer
         * com o que tem (até {@link #MAX_OPTIONS}) e mais um, o primeiro do ingrediente que tem receita.
         */
        boolean consume(Need need, int n, int depth) {
            int left = n;
            List<Item> have = new ArrayList<>();
            for (Item it : need.items()) {
                if (this.inv.getOrDefault(it, 0) > 0) {
                    have.add(it);
                }
            }
            have.sort(Comparator.comparingInt((Item i) -> this.inv.get(i)).reversed());
            for (Item it : have) {
                int take = Math.min(left, this.inv.get(it));
                this.inv.merge(it, -take, Integer::sum);
                left -= take;
                if (left == 0) {
                    return true;
                }
            }
            if (this.search.spend()) {
                this.missing.merge(representative(need), left, Integer::sum);
                return false;
            }
            List<Item> promising = new ArrayList<>();
            Item fallback = null;
            for (Item opt : need.items()) {
                if (this.producing.contains(opt)) {
                    continue;
                }
                List<Entry> rs = this.search.normal(opt);
                if (rs.isEmpty()) {
                    continue;
                }
                if (fallback == null) {
                    fallback = opt;
                }
                if (promising.size() < MAX_OPTIONS) {
                    for (Entry e : rs) {
                        if (this.directlyPossible(e)) {
                            promising.add(opt);
                            break;
                        }
                    }
                } else {
                    break; // já tem as opções e o primeiro com receita
                }
            }
            List<Item> tries = new ArrayList<>(promising);
            if (fallback != null && !tries.contains(fallback)) {
                tries.add(fallback);
            }
            Planner best = null;
            if (depth < MAX_DEPTH) {
                for (Item opt : tries) {
                    Planner t = this.copy();
                    int before = t.inv.getOrDefault(opt, 0);
                    if (t.produce(opt, before + left, depth + 1)) {
                        t.inv.merge(opt, -left, Integer::sum);
                        this.adopt(t);
                        return true;
                    }
                    if (best == null || t.missingTotal() < best.missingTotal()) {
                        best = t;
                    }
                    if (this.search.exhausted) {
                        break;
                    }
                }
            }
            int direct = this.missingTotal() + left;
            if (best != null && best.missingTotal() < direct) {
                this.adopt(best);
            } else {
                this.missing.merge(representative(need), left, Integer::sum);
            }
            return false;
        }
    }

    /** Id do item que representa o ingrediente no "missing" (o primeiro dele). */
    private static String representative(Need need) {
        return need.items().isEmpty() ? "?" : CompanionWork.id(need.items().get(0));
    }

    // ================================================================== fabricação real

    /** O que ele carrega por item, para o plano. */
    static Map<Item, Integer> inventory(CompanionEntity mob) {
        return CompanionWork.materials(mob);
    }

    /**
     * Fabrica UMA vez a receita com o que carrega (mochila e mãos): consome os ingredientes, guarda o
     * resultado e as sobras (balde vazio...); o que não couber cai aos pés dele. Devolve uma cópia do
     * resultado, ou vazio se faltou material.
     */
    static ItemStack craftOnce(ServerLevel level, CompanionEntity mob, Entry e) {
        Map<Integer, Integer> used = new HashMap<>();
        List<ItemStack> grid = new ArrayList<>(e.slots().size());
        for (Optional<Ingredient> slot : e.slots()) {
            if (slot.isEmpty()) {
                grid.add(ItemStack.EMPTY);
                continue;
            }
            int loc = findLocation(mob, slot.get(), used);
            if (loc == NO_LOCATION) {
                return ItemStack.EMPTY;
            }
            used.merge(loc, 1, Integer::sum);
            grid.add(stackAt(mob, loc).copyWithCount(1));
        }
        CraftingInput input = CraftingInput.of(e.width(), e.height(), grid);
        if (!e.recipe().matches(input, level)) {
            return ItemStack.EMPTY;
        }
        ItemStack result = e.recipe().assemble(input);
        if (result.isEmpty()) {
            return ItemStack.EMPTY;
        }
        NonNullList<ItemStack> remaining = e.recipe().getRemainingItems(input);
        for (Map.Entry<Integer, Integer> u : used.entrySet()) {
            removeAt(mob, u.getKey(), u.getValue());
        }
        ItemStack copy = result.copy();
        CompanionWork.store(level, mob, result);
        for (ItemStack r : remaining) {
            if (!r.isEmpty()) {
                CompanionWork.store(level, mob, r.copy());
            }
        }
        return copy;
    }

    private static int findLocation(CompanionEntity mob, Ingredient ing, Map<Integer, Integer> used) {
        SimpleContainer bp = mob.getBackpack();
        for (int i = 0; i < bp.getContainerSize(); i++) {
            ItemStack s = bp.getItem(i);
            if (!s.isEmpty() && ing.test(s) && s.getCount() > used.getOrDefault(i, 0)) {
                return i;
            }
        }
        for (int loc : new int[]{LOC_OFF, LOC_MAIN}) {
            ItemStack s = stackAt(mob, loc);
            if (!s.isEmpty() && ing.test(s) && s.getCount() > used.getOrDefault(loc, 0)) {
                return loc;
            }
        }
        return NO_LOCATION;
    }

    private static ItemStack stackAt(CompanionEntity mob, int loc) {
        if (loc == LOC_MAIN) {
            return mob.getMainHandItem();
        }
        if (loc == LOC_OFF) {
            return mob.getOffhandItem();
        }
        return mob.getBackpack().getItem(loc);
    }

    private static void removeAt(CompanionEntity mob, int loc, int n) {
        if (loc >= 0) {
            mob.getBackpack().removeItem(loc, n);
            return;
        }
        EquipmentSlot slot = loc == LOC_MAIN ? EquipmentSlot.MAINHAND : EquipmentSlot.OFFHAND;
        ItemStack s = mob.getItemBySlot(slot);
        s.shrink(n);
        if (s.isEmpty()) {
            mob.setItemSlot(slot, ItemStack.EMPTY);
        }
    }
}
