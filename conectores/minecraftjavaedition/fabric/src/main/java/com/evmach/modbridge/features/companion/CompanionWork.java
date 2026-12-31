package com.evmach.modbridge.features.companion;

import com.evmach.modbridge.features.util.ProtoValues;
import com.evmach.modbridge.protocol.v1.Value;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Set;
import java.util.function.Predicate;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.Holder;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.core.registries.Registries;
import net.minecraft.resources.Identifier;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.tags.FluidTags;
import net.minecraft.tags.TagKey;
import net.minecraft.util.Mth;
import net.minecraft.world.InteractionResult;
import net.minecraft.world.SimpleContainer;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.EquipmentSlot;
import net.minecraft.world.entity.LivingEntity;
import net.minecraft.world.entity.ai.attributes.Attribute;
import net.minecraft.world.entity.ai.attributes.Attributes;
import net.minecraft.world.entity.item.ItemEntity;
import net.minecraft.world.item.BlockItem;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.context.DirectionalPlaceContext;
import net.minecraft.world.level.BlockGetter;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.material.FluidState;
import net.minecraft.world.phys.AABB;
import net.minecraft.world.phys.Vec3;

/**
 * Primitivas das ações do companheiro (craft, place, break_block): o que ele carrega (contar, tirar, guardar),
 * ferramentas (escolha e tempo de quebra do jogador), segurança (lava, água, chão firme, permissões do dono), colocar
 * blocos sem jogador (como um dispensador) e recolher drops. Nenhuma decisão de onde ir ou o que quebrar mora aqui.
 */
final class CompanionWork {
    static final Direction[] DIRECTIONS = Direction.values();

    /** Tipo de ferramenta do bloco (dados do jogo: data/minecraft/tags/block/mineable/*.json) e as ferramentas de cada tipo. */
    static final TagKey<Block> MINEABLE_AXE = blockTag("mineable/axe");
    static final TagKey<Block> MINEABLE_PICKAXE = blockTag("mineable/pickaxe");
    static final TagKey<Block> MINEABLE_SHOVEL = blockTag("mineable/shovel");
    static final TagKey<Block> MINEABLE_HOE = blockTag("mineable/hoe");
    static final TagKey<Block> LEAVES = blockTag("leaves");
    static final TagKey<Item> AXES = itemTag("axes");
    static final TagKey<Item> PICKAXES = itemTag("pickaxes");
    static final TagKey<Item> SHOVELS = itemTag("shovels");
    static final TagKey<Item> HOES = itemTag("hoes");
    /** Abaixo disto da durabilidade, a ferramenta é "gasta": ele prefere outra (ou a mão). */
    private static final double WORN_FRACTION = 0.05;

    static final int TOOL_MISSING = Integer.MIN_VALUE;
    static final int TOOL_NONE = -2;
    static final int TOOL_MAIN = -1;

    /** Ferramentas de teste para dizer qual falta ("needed"), da mais simples para a melhor. */
    private static final String[] TOOL_PROBES = {
            "wooden_pickaxe", "stone_pickaxe", "copper_pickaxe", "iron_pickaxe", "diamond_pickaxe", "netherite_pickaxe",
            "wooden_shovel", "wooden_axe", "wooden_hoe", "shears", "wooden_sword",
    };

    /** O que ele pode largar no chão para abrir espaço na mochila (nunca o que o jogador pediu). */
    private static final Set<Item> JUNK = Set.of(Items.DIRT, Items.COARSE_DIRT, Items.ROOTED_DIRT, Items.MUD,
            Items.GRAVEL, Items.SAND, Items.RED_SAND, Items.GRANITE, Items.DIORITE, Items.ANDESITE, Items.TUFF,
            Items.CALCITE, Items.DRIPSTONE_BLOCK, Items.POINTED_DRIPSTONE, Items.SMOOTH_BASALT, Items.FLINT);

    /** Além do {@link #JUNK}: o que pode ir para a mão quando a mochila está cheia e é preciso desocupar a mão. */
    private static final Set<Item> SWAP_JUNK = Set.of(Items.COBBLESTONE, Items.COBBLED_DEEPSLATE, Items.NETHERRACK);

    /** Só a tabela bloco → ferramenta (dado do jogo, não do mundo): nada do terreno fica guardado entre tarefas. */
    private static final Map<Block, String> NEEDED_CACHE = new HashMap<>();

    private CompanionWork() {
    }

    static TagKey<Block> blockTag(String path) {
        return TagKey.create(Registries.BLOCK, Identifier.withDefaultNamespace(path));
    }

    static TagKey<Item> itemTag(String path) {
        return TagKey.create(Registries.ITEM, Identifier.withDefaultNamespace(path));
    }

    // ================================================================== ids e listas

    static String id(Item item) {
        return BuiltInRegistries.ITEM.getKey(item).toString();
    }

    static String id(Block block) {
        return BuiltInRegistries.BLOCK.getKey(block).toString();
    }

    /** Item pelo id ("torch", "minecraft:raw_iron"), ou null (vazio, #tag, desconhecido ou ar). */
    static Item item(String raw) {
        String t = raw == null ? "" : raw.trim().toLowerCase(Locale.ROOT);
        if (t.isEmpty() || t.startsWith("#")) {
            return null;
        }
        Identifier id = Identifier.tryParse(t);
        if (id == null || !BuiltInRegistries.ITEM.containsKey(id)) {
            return null;
        }
        Item item = BuiltInRegistries.ITEM.getValue(id);
        return item == Items.AIR ? null : item;
    }

    /** Mapa id -> quantidade como lista "id xN" (formato do protocolo). */
    static List<String> countList(Map<String, Integer> counts) {
        List<String> out = new ArrayList<>();
        for (Map.Entry<String, Integer> e : counts.entrySet()) {
            if (e.getValue() > 0) {
                out.add(e.getKey() + " x" + e.getValue());
            }
        }
        return out;
    }

    static Value countValue(Map<String, Integer> counts) {
        return ProtoValues.strList(countList(counts));
    }

    // ================================================================== o que ele carrega

    /** Quantos itens que passam no teste ele carrega (mochila e mãos; a armadura não conta). */
    static int count(CompanionEntity mob, Predicate<ItemStack> test) {
        int n = 0;
        SimpleContainer bp = mob.getBackpack();
        for (int i = 0; i < bp.getContainerSize(); i++) {
            ItemStack s = bp.getItem(i);
            if (!s.isEmpty() && test.test(s)) {
                n += s.getCount();
            }
        }
        ItemStack off = mob.getOffhandItem();
        if (!off.isEmpty() && test.test(off)) {
            n += off.getCount();
        }
        ItemStack main = mob.getMainHandItem();
        if (!main.isEmpty() && test.test(main)) {
            n += main.getCount();
        }
        return n;
    }

    static int count(CompanionEntity mob, Item item) {
        return count(mob, s -> s.is(item));
    }

    /** Tudo o que ele pode usar como material (mochila e mãos), somado por item. */
    static Map<Item, Integer> materials(CompanionEntity mob) {
        Map<Item, Integer> out = new HashMap<>();
        SimpleContainer bp = mob.getBackpack();
        for (int i = 0; i < bp.getContainerSize(); i++) {
            ItemStack s = bp.getItem(i);
            if (!s.isEmpty()) {
                out.merge(s.getItem(), s.getCount(), Integer::sum);
            }
        }
        for (ItemStack s : new ItemStack[]{mob.getOffhandItem(), mob.getMainHandItem()}) {
            if (!s.isEmpty()) {
                out.merge(s.getItem(), s.getCount(), Integer::sum);
            }
        }
        return out;
    }

    /** Tira até {@code n} itens que passam no teste (mochila, depois mão secundária e principal). */
    static List<ItemStack> take(CompanionEntity mob, Predicate<ItemStack> test, int n) {
        List<ItemStack> out = new ArrayList<>();
        int left = n;
        SimpleContainer bp = mob.getBackpack();
        for (int i = 0; i < bp.getContainerSize() && left > 0; i++) {
            ItemStack s = bp.getItem(i);
            if (!s.isEmpty() && test.test(s)) {
                ItemStack got = bp.removeItem(i, Math.min(left, s.getCount()));
                left -= got.getCount();
                out.add(got);
            }
        }
        for (EquipmentSlot slot : new EquipmentSlot[]{EquipmentSlot.OFFHAND, EquipmentSlot.MAINHAND}) {
            if (left <= 0) {
                break;
            }
            ItemStack s = mob.getItemBySlot(slot);
            if (!s.isEmpty() && test.test(s)) {
                ItemStack got = s.split(Math.min(left, s.getCount()));
                if (s.isEmpty()) {
                    mob.setItemSlot(slot, ItemStack.EMPTY);
                }
                left -= got.getCount();
                out.add(got);
            }
        }
        return out;
    }

    /** Guarda a pilha (como quem recebe: arma melhor na mão...); o que não couber cai aos pés dele. Devolve quanto guardou. */
    static int store(ServerLevel level, CompanionEntity mob, ItemStack stack) {
        if (stack == null || stack.isEmpty()) {
            return 0;
        }
        CompanionEntity.Stored stored = mob.receiveItem(stack);
        if (!stored.remainder().isEmpty()) {
            dropAtFeet(level, mob, stored.remainder().copy());
        }
        return stored.count();
    }

    /** Solta a pilha aos pés dele, marcada como jogada por ele (ele não a pega de volta sozinho). */
    static void dropAtFeet(ServerLevel level, CompanionEntity mob, ItemStack stack) {
        if (stack.isEmpty()) {
            return;
        }
        ItemEntity drop = new ItemEntity(level, mob.getX(), mob.getY() + 0.3, mob.getZ(), stack);
        drop.setDefaultPickUpDelay();
        drop.setThrower(mob);
        level.addFreshEntity(drop);
    }

    // ================================================================== ferramentas

    /**
     * Ferramenta para o bloco, pelo TIPO (tags do jogo): {@code mineable/axe} → machado, {@code mineable/pickaxe} →
     * picareta, {@code mineable/shovel} → pá, {@code mineable/hoe} → enxada; tesoura nas folhas (e no que ela corta:
     * teia, lã, cipó), a melhor para elas. Entre as do tipo certo, a mais rápida ({@code getDestroySpeed}); empate →
     * a com mais durabilidade sobrando. Nunca uma arma (espada, tridente, maça...) e nunca uma ferramenta gasta (menos
     * de ~5% de durabilidade: não usa até quebrar). Devolve o índice na mochila (>= 0), {@link #TOOL_MAIN} (a da mão),
     * {@link #TOOL_NONE} (sem a do tipo, ou bloco sem tipo: mão vazia) ou {@link #TOOL_MISSING} (o bloco exige a
     * ferramenta certa — {@code requiresCorrectToolForDrops} — e ele não tem uma que sirva).
     */
    static int chooseTool(CompanionEntity mob, BlockState state) {
        boolean requires = state.requiresCorrectToolForDrops();
        int best = TOOL_NONE;
        float bestSpeed = 0.0F;
        int bestLeft = -1;
        ItemStack main = mob.getMainHandItem();
        if (fitsBlock(main, state, requires)) {
            best = TOOL_MAIN;
            bestSpeed = main.getDestroySpeed(state);
            bestLeft = durabilityLeft(main);
        }
        SimpleContainer bp = mob.getBackpack();
        for (int i = 0; i < bp.getContainerSize(); i++) {
            ItemStack s = bp.getItem(i);
            if (!fitsBlock(s, state, requires)) {
                continue;
            }
            float speed = s.getDestroySpeed(state);
            int left = durabilityLeft(s);
            if (best == TOOL_NONE || speed > bestSpeed || (speed == bestSpeed && left > bestLeft)) {
                best = i;
                bestSpeed = speed;
                bestLeft = left;
            }
        }
        return best == TOOL_NONE && requires ? TOOL_MISSING : best;
    }

    /** Ferramenta do tipo do bloco, inteira, e (se o bloco exige) a certa para o drop. */
    private static boolean fitsBlock(ItemStack stack, BlockState state, boolean requires) {
        return rightKind(stack, state) && !worn(stack) && (!requires || stack.isCorrectToolForDrops(state));
    }

    /** O item é ferramenta do tipo indicado para o bloco (tags {@code mineable/*}; tesoura nas folhas e no que corta). */
    static boolean rightKind(ItemStack stack, BlockState state) {
        if (stack.isEmpty()) {
            return false;
        }
        if (stack.is(Items.SHEARS)) {
            return state.is(LEAVES) || stack.getDestroySpeed(state) > 1.0F;
        }
        return (state.is(MINEABLE_AXE) && stack.is(AXES)) || (state.is(MINEABLE_PICKAXE) && stack.is(PICKAXES))
                || (state.is(MINEABLE_SHOVEL) && stack.is(SHOVELS)) || (state.is(MINEABLE_HOE) && stack.is(HOES));
    }

    /** Durabilidade no fim (até ~5% ou a última): ele não usa a ferramenta até quebrar. */
    static boolean worn(ItemStack stack) {
        if (!stack.isDamageableItem()) {
            return false;
        }
        int left = stack.getMaxDamage() - stack.getDamageValue();
        return left <= Math.max(1, (int) Math.ceil(stack.getMaxDamage() * WORN_FRACTION));
    }

    private static int durabilityLeft(ItemStack stack) {
        return stack.isDamageableItem() ? stack.getMaxDamage() - stack.getDamageValue() : Integer.MAX_VALUE;
    }

    /**
     * Põe na mão o escolhido por {@link #chooseTool}: a ferramenta da mochila vai para a mão (troca); com
     * {@link #TOOL_NONE}, desocupa a mão ({@link #freeMainHand}). Lembra antes o que ele segurava
     * ({@link CompanionEntity#restoreWeapon} devolve no fim).
     */
    static void equip(CompanionEntity mob, int choice) {
        if (choice >= 0) {
            mob.rememberHeld();
            mob.swapWithBackpack(EquipmentSlot.MAINHAND, choice);
        } else if (choice == TOOL_NONE) {
            freeMainHand(mob);
        }
    }

    /**
     * Mão vazia para quebrar sem a ferramenta do tipo: o que estiver na mão (arma, bloco, tocha, comida, ferramenta
     * do tipo errado) vai para a mochila; mochila cheia → troca com um entulho dela (terra, cascalho... pedregulho),
     * que fica na mão. false se não deu: ele segue com o item na mão, mas quebra na velocidade da mão e sem gastar a
     * durabilidade dele (quem quebra trata {@link #TOOL_NONE} como mão vazia).
     */
    static boolean freeMainHand(CompanionEntity mob) {
        ItemStack main = mob.getMainHandItem();
        if (main.isEmpty()) {
            return true;
        }
        mob.rememberHeld();
        if (mob.fitsInBackpack(main)) {
            ItemStack rest = mob.getBackpack().addItem(main.copy());
            mob.setItemSlot(EquipmentSlot.MAINHAND, rest);
            return rest.isEmpty();
        }
        if (JUNK.contains(main.getItem()) || SWAP_JUNK.contains(main.getItem())) {
            return false; // já é entulho na mão: trocar por outro não muda nada
        }
        int junk = junkSlot(mob);
        if (junk < 0) {
            return false;
        }
        mob.swapWithBackpack(EquipmentSlot.MAINHAND, junk);
        return true;
    }

    /** O entulho de menor valor da mochila (terra, cascalho, pedras decorativas; depois pedregulho), ou -1. */
    private static int junkSlot(CompanionEntity mob) {
        SimpleContainer bp = mob.getBackpack();
        int fallback = -1;
        for (int i = 0; i < bp.getContainerSize(); i++) {
            ItemStack s = bp.getItem(i);
            if (s.isEmpty()) {
                continue;
            }
            if (JUNK.contains(s.getItem())) {
                return i;
            }
            if (fallback < 0 && SWAP_JUNK.contains(s.getItem())) {
                fallback = i;
            }
        }
        return fallback;
    }

    /** A ferramenta mais simples que serviria ("stone_pickaxe"), ou "" se nenhuma das conhecidas serve. */
    static String neededTool(BlockState state) {
        return NEEDED_CACHE.computeIfAbsent(state.getBlock(), b -> {
            for (String path : TOOL_PROBES) {
                Identifier key = Identifier.withDefaultNamespace(path);
                if (BuiltInRegistries.ITEM.containsKey(key)
                        && new ItemStack(BuiltInRegistries.ITEM.getValue(key)).isCorrectToolForDrops(state)) {
                    return path;
                }
            }
            return "";
        });
    }

    /** Progresso de quebra por tick com a fórmula do jogador (sem efeitos de poção). */
    static float progressPerTick(CompanionEntity mob, ServerLevel level, BlockPos pos, BlockState state, ItemStack tool) {
        float hardness = state.getDestroySpeed(level, pos);
        if (hardness < 0.0F) {
            return 0.0F;
        }
        if (hardness == 0.0F) {
            return 1.0F;
        }
        float speed = tool.isEmpty() ? 1.0F : tool.getDestroySpeed(state);
        if (speed > 1.0F) {
            speed += (float) attribute(mob, Attributes.MINING_EFFICIENCY, 0.0);
        }
        speed *= (float) attribute(mob, Attributes.BLOCK_BREAK_SPEED, 1.0);
        if (mob.isEyeInFluid(FluidTags.WATER)) {
            speed *= (float) attribute(mob, Attributes.SUBMERGED_MINING_SPEED, 0.2);
        }
        if (!mob.onGround()) {
            speed /= 5.0F;
        }
        boolean correct = !state.requiresCorrectToolForDrops() || (!tool.isEmpty() && tool.isCorrectToolForDrops(state));
        return speed / hardness / (correct ? 30.0F : 100.0F);
    }

    private static double attribute(CompanionEntity mob, Holder<Attribute> attribute, double fallback) {
        return mob.getAttributes().hasAttribute(attribute) ? mob.getAttributeValue(attribute) : fallback;
    }

    // ================================================================== segurança

    /**
     * Quebrar {@code pos} não abre caminho para lava (nenhum vizinho com lava) nem para água por cima;
     * {@code strict} (escada/túnel) também recusa água dos lados.
     */
    static boolean safeToBreak(BlockGetter level, BlockPos pos, boolean strict) {
        if (level.getFluidState(pos).is(FluidTags.LAVA)) {
            return false;
        }
        for (Direction d : DIRECTIONS) {
            FluidState f = level.getFluidState(pos.relative(d));
            if (f.isEmpty()) {
                continue;
            }
            if (f.is(FluidTags.LAVA)) {
                return false;
            }
            if (f.is(FluidTags.WATER) && (d == Direction.UP || (strict && d != Direction.DOWN))) {
                return false;
            }
        }
        return true;
    }

    /** "lava", "water" ou "" — o que torna {@code pos} perigoso de quebrar (para o motivo do fim). */
    static String danger(BlockGetter level, BlockPos pos) {
        boolean water = false;
        for (Direction d : DIRECTIONS) {
            FluidState f = level.getFluidState(pos.relative(d));
            if (f.is(FluidTags.LAVA)) {
                return "lava";
            }
            if (f.is(FluidTags.WATER)) {
                water = true;
            }
        }
        if (level.getFluidState(pos).is(FluidTags.LAVA)) {
            return "lava";
        }
        return water ? "water" : "";
    }

    /** Chão firme (com colisão, sem lava) em {@code below}. */
    static boolean solidFloor(ServerLevel level, BlockPos below) {
        BlockState s = level.getBlockState(below);
        return !s.getCollisionShape(level, below).isEmpty() && !s.getFluidState().is(FluidTags.LAVA);
    }

    /** Alguém (ele ou o dono) está pisando nesse bloco. */
    static boolean supportsSomeone(CompanionEntity mob, BlockPos pos) {
        if (standsOn(mob, pos)) {
            return true;
        }
        Entity owner = mob.getOwner();
        return owner != null && owner.level() == mob.level() && standsOn(owner, pos);
    }

    private static boolean standsOn(Entity e, BlockPos pos) {
        AABB bb = e.getBoundingBox();
        int y = Mth.floor(bb.minY - 0.2);
        return pos.getY() == y
                && pos.getX() >= Mth.floor(bb.minX) && pos.getX() <= Mth.floor(bb.maxX - 1.0E-7)
                && pos.getZ() >= Mth.floor(bb.minZ) && pos.getZ() <= Mth.floor(bb.maxZ - 1.0E-7);
    }

    /** Permissões do dono (como na mineração): borda do mundo, proteção do spawn e modo aventura/espectador. */
    static boolean allowed(ServerLevel level, CompanionEntity mob, BlockPos pos) {
        return allowedFor(level, mob.getOwner(), pos);
    }

    /** {@link #allowed} com as permissões de um dono qualquer (protocolo 1.7: o próprio jogador no piloto automático). */
    static boolean allowedFor(ServerLevel level, Entity owner, BlockPos pos) {
        if (level.isOutsideBuildHeight(pos) || !level.getWorldBorder().isWithinBounds(pos)) {
            return false;
        }
        if (owner instanceof ServerPlayer player) {
            if (!level.mayInteract(player, pos)) {
                return false;
            }
            return !player.blockActionRestricted(level, pos, player.gameMode());
        }
        return true;
    }

    // ================================================================== colocar blocos

    /**
     * Coloca em {@code pos} um bloco do item que ele carrega, sem jogador (como um dispensador:
     * {@link DirectionalPlaceContext}); {@code look} decide a orientação (tochas tentam o chão primeiro e depois
     * a parede nessa direção). Gasta 1 item. true se colocou.
     */
    static boolean placeBlock(ServerLevel level, CompanionEntity mob, Item item, BlockPos pos, Direction look) {
        return placeBlock(level, mob, item, pos, look, Direction.UP);
    }

    /**
     * {@link #placeBlock} com a face clicada (protocolo 1.8: {@code place.face}): o bloco novo encosta na face
     * {@code clicked} do bloco de apoio ({@code pos - clicked}), como o clique de um jogador — troncos deitam, tochas
     * vão para a parede, lajes pegam a metade certa.
     */
    static boolean placeBlock(ServerLevel level, CompanionEntity mob, Item item, BlockPos pos, Direction look,
                              Direction clicked) {
        if (!(item instanceof BlockItem blockItem) || !allowed(level, mob, pos)) {
            return false;
        }
        List<ItemStack> taken = take(mob, s -> s.is(item), 1);
        if (taken.isEmpty()) {
            return false;
        }
        ItemStack one = taken.get(0);
        InteractionResult result = blockItem.place(new DirectionalPlaceContext(level, pos, look, one, clicked));
        if (!one.isEmpty()) {
            store(level, mob, one); // não colocou (ou sobrou): volta para a mochila
        }
        boolean placed = result.consumesAction() && !level.getBlockState(pos).canBeReplaced();
        if (placed) {
            // Dele, não do jogador: apaga anotação velha na posição e pode tirar de volta nesta tarefa.
            PlacedBlocks.forget(level, pos);
            mob.breakRules().markOwn(pos, level.getBlockState(pos).getBlock());
        }
        return placed;
    }

    /** Dá para pôr um bloco em {@code p}: substituível, sem fluido, chão firme embaixo e ninguém ali. */
    static boolean placeable(ServerLevel level, BlockPos p) {
        BlockState s = level.getBlockState(p);
        if (!s.canBeReplaced() || !s.getFluidState().isEmpty() || !solidFloor(level, p.below())) {
            return false;
        }
        return level.getEntitiesOfClass(LivingEntity.class, new AABB(p), e -> e.isAlive() && !e.isSpectator()).isEmpty();
    }

    /** Um lugar livre perto dele para pôr um bloco: à frente, dos lados, atrás (a 1 e 2 blocos; mesmo nível, +1 e -1). */
    static BlockPos placeSpotNear(ServerLevel level, CompanionEntity mob) {
        BlockPos feet = mob.blockPosition();
        Direction f = mob.getDirection();
        Direction[] order = {f, f.getClockWise(), f.getCounterClockWise(), f.getOpposite()};
        int[] dys = {0, 1, -1};
        for (int dist = 1; dist <= 2; dist++) {
            for (Direction d : order) {
                for (int dy : dys) {
                    BlockPos p = feet.relative(d, dist).above(dy);
                    if (placeable(level, p) && allowed(level, mob, p) && !supportsSomeone(mob, p.below())) {
                        return p;
                    }
                }
            }
        }
        return null;
    }

    // ================================================================== drops

    /**
     * Recolhe para a mochila os itens recém-caídos (sem dono, idade &lt; 100 ticks) a até {@code radius} de
     * {@code center} que passam no filtro; soma em {@code into} ("id" -> quantidade). true se algo não coube.
     */
    static boolean collectDrops(ServerLevel level, CompanionEntity mob, Vec3 center, double radius,
                                Predicate<ItemStack> filter, Map<String, Integer> into) {
        AABB box = new AABB(BlockPos.containing(center)).inflate(radius);
        List<ItemEntity> found = level.getEntitiesOfClass(ItemEntity.class, box,
                e -> e.isAlive() && !e.getItem().isEmpty() && e.getOwner() == null && e.getAge() < 100);
        boolean full = false;
        for (ItemEntity e : found) {
            ItemStack stack = e.getItem();
            if (filter != null && !filter.test(stack)) {
                continue;
            }
            String id = CompanionEvents.itemId(stack);
            CompanionEntity.Stored stored = mob.receiveItem(stack);
            if (stored.count() > 0) {
                mob.take(e, stored.count());
                into.merge(id, stored.count(), Integer::sum);
            }
            if (stored.remainder().isEmpty()) {
                e.discard();
            } else {
                if (stored.count() > 0) {
                    e.setItem(stored.remainder().copy());
                }
                full = true;
            }
        }
        return full;
    }
}
