package com.evmach.modbridge.features.companion;

import com.evmach.modbridge.features.util.ProtoValues;
import com.evmach.modbridge.protocol.v1.Event;
import com.evmach.modbridge.server.EntityMapper;
import com.evmach.modbridge.server.ServerEvents;
import java.util.Arrays;
import java.util.List;
import net.minecraft.core.particles.ParticleTypes;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.sounds.SoundEvents;
import net.minecraft.tags.DamageTypeTags;
import net.minecraft.world.SimpleContainer;
import net.minecraft.world.damagesource.DamageSource;
import net.minecraft.world.effect.MobEffectInstance;
import net.minecraft.world.effect.MobEffects;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.Mob;
import net.minecraft.world.entity.item.ItemEntity;
import net.minecraft.world.entity.monster.Enemy;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.phys.AABB;

/**
 * Vida do companheiro (protocolo 1.6), lado servidor: desligar em vez de morrer, recarga, religar e
 * cura com minérios.
 *
 * <ul>
 *   <li><b>Desligar</b>: dano que zeraria a vida (exceto void e {@code /kill}, que ignoram
 *       invulnerabilidade) deixa a vida no mínimo e o desliga: sentado com a cabeça caída, viseira e
 *       antena apagadas, invulnerável, ignorado pelos monstros, sem executar ações (o controlador
 *       termina a ação com {@code reason = "shutdown"}), com mochila e equipamento.</li>
 *   <li><b>Recarga</b>: 50% da vida em ~3 min; minérios dados pelo jogador curam na hora. Aos 50% religa:
 *       tela "inicializando" (~2 s), levanta e volta ao automático (seguindo o dono, se seguia).</li>
 *   <li><b>Cura com minérios</b> (fração da vida máxima): carvão/carvão vegetal 10%, cobre cru/barra 15%,
 *       redstone 20%, lápis-lazúli 20%, ferro cru/barra 30%, ouro cru/barra 50%, esmeralda 75%, diamante
 *       100%, netherita (barra/sucata) 100% + Resistência por 30 s. Blocos não contam. Dado pelo jogador
 *       (agachado + clique ou jogado perto) com ele ferido → come na hora; com vida &lt; 40% e fora de
 *       combate → come da mochila o menor que resolva.</li>
 * </ul>
 * Fora de combate (8 s sem dano), a vida também volta sozinha: meio coração a cada 3 s, sem evento.
 * Eventos {@code companion.healed}, {@code companion.shutdown} e {@code companion.rebooted}; protocolo 1.9: junto
 * com eles, {@code companion.downed}/{@code companion.recovered} e {@code companion.control_released}/
 * {@code control_restored} ({@link CompanionControl}).
 */
public final class CompanionVitals {
    public static final String HEALED = "companion.healed";
    public static final String SHUTDOWN = "companion.shutdown";
    public static final String REBOOTED = "companion.rebooted";
    public static final String SOURCE_GIVEN = "given";
    public static final String SOURCE_BACKPACK = "backpack";

    /** Vida mínima com que ele fica ao desligar (a entidade continua viva). */
    static final float MIN_HEALTH = 1.0F;
    /** Religa ao chegar a esta fração da vida máxima. */
    static final float REBOOT_AT = 0.5F;
    /** Recarga sozinho: REBOOT_AT da vida máxima em ~3 min (aplicada a cada segundo). */
    static final int RECHARGE_TICKS = 3 * 60 * 20;
    /** Tela "inicializando" antes de levantar (o cliente anima a barra e a pose por este tempo). */
    public static final int BOOT_TICKS = 40;
    /** Come da mochila abaixo desta fração (e só até ela: o menor que resolva). */
    static final float LOW_HEALTH = 0.4F;
    /** Sem levar dano há este tempo = fora de combate imediato. */
    static final int COMBAT_GRACE_TICKS = 60;
    /** Sem levar dano há este tempo, começa a se recuperar sozinho: meio coração a cada REST_HEAL_INTERVAL. */
    private static final int REST_TICKS = 8 * 20;
    private static final int REST_HEAL_INTERVAL = 3 * 20;
    private static final int EAT_INTERVAL = 10;
    private static final double THROWN_RADIUS = 3.0;
    /** Unidade da tabela de cura: 5% da vida máxima. */
    private static final float UNIT = 0.05F;

    /** Item de cura e quanto cura, em unidades de 5% da vida máxima. Mesma unidade: o primeiro é preferido. */
    private record Cure(Item item, int units) {
    }

    private static List<Cure> cures;

    private final CompanionEntity mob;
    private boolean wasFollowing;
    private long lastDamageAt = Long.MIN_VALUE / 2;
    private int eatCooldown;

    CompanionVitals(CompanionEntity mob) {
        this.mob = mob;
    }

    private static List<Cure> cures() {
        if (cures == null) {
            cures = List.of(
                    new Cure(Items.CHARCOAL, 2), new Cure(Items.COAL, 2),
                    new Cure(Items.RAW_COPPER, 3), new Cure(Items.COPPER_INGOT, 3),
                    new Cure(Items.REDSTONE, 4), new Cure(Items.LAPIS_LAZULI, 4),
                    new Cure(Items.RAW_IRON, 6), new Cure(Items.IRON_INGOT, 6),
                    new Cure(Items.RAW_GOLD, 10), new Cure(Items.GOLD_INGOT, 10),
                    new Cure(Items.EMERALD, 15),
                    new Cure(Items.DIAMOND, 20), new Cure(Items.NETHERITE_SCRAP, 20), new Cure(Items.NETHERITE_INGOT, 20));
        }
        return cures;
    }

    private static int cureIndex(ItemStack stack) {
        if (stack == null || stack.isEmpty()) {
            return -1;
        }
        List<Cure> list = cures();
        for (int i = 0; i < list.size(); i++) {
            if (stack.is(list.get(i).item())) {
                return i;
            }
        }
        return -1;
    }

    /** true se o item cura o companheiro (minério/lingote da tabela; blocos não contam). */
    public static boolean isCure(ItemStack stack) {
        return cureIndex(stack) >= 0;
    }

    /** Como {@link #isCure} pelo ID ("minecraft:raw_iron"). */
    static boolean isCureId(String id) {
        if (id == null || id.isEmpty()) {
            return false;
        }
        for (Cure c : cures()) {
            if (BuiltInRegistries.ITEM.getKey(c.item()).toString().equals(id)) {
                return true;
            }
        }
        return false;
    }

    /** Fração da vida máxima que o item cura (0 se não cura). */
    public static float cureFraction(ItemStack stack) {
        int i = cureIndex(stack);
        return i < 0 ? 0.0F : cures().get(i).units() * UNIT;
    }

    /** Dano que remove de verdade (void, /kill): ignora invulnerabilidade. */
    static boolean bypasses(DamageSource source) {
        return source != null && source.is(DamageTypeTags.BYPASSES_INVULNERABILITY);
    }

    // ------------------------------------------------------------------ persistência

    boolean wasFollowing() {
        return this.wasFollowing;
    }

    void setWasFollowing(boolean value) {
        this.wasFollowing = value;
    }

    // ------------------------------------------------------------------ dano / desligar

    void onDamaged() {
        this.lastDamageAt = this.now();
    }

    /** Vida chegou a 0 por um dano comum: desliga (a vida já ficou em {@link #MIN_HEALTH}). */
    void shutDown(ServerLevel level, DamageSource cause) {
        if (this.mob.getPowerState() != CompanionEntity.POWER_ON) {
            return;
        }
        long now = this.now();
        this.wasFollowing = "follow".equals(this.mob.controller().currentAction());
        this.mob.setPowerState(CompanionEntity.POWER_OFF, now);
        this.mob.getNavigation().stop();
        this.mob.setTarget(null);
        this.mob.stopUsingItem();
        this.mob.clearFire();
        // Monstros perdem o alvo (e não voltam a mirar: canBeSeenAsEnemy() = false enquanto desligado).
        AABB box = this.mob.getBoundingBox().inflate(32.0);
        for (Mob m : level.getEntitiesOfClass(Mob.class, box, m -> m != this.mob && m.getTargetUnchecked() == this.mob)) {
            m.setTarget(null);
        }
        this.mob.playSound(SoundEvents.BEACON_DEACTIVATE, 1.0F, 1.3F);
        level.sendParticles(ParticleTypes.SMOKE, this.mob.getX(), this.mob.getY() + this.mob.getBbHeight() * 0.8,
                this.mob.getZ(), 16, 0.25, 0.25, 0.25, 0.02);

        String causeName = cause == null ? "unknown" : cause.typeHolder().getRegisteredName();
        Event.Builder e = Event.newBuilder()
                .setType(SHUTDOWN)
                .setTimestampMs(System.currentTimeMillis())
                .setSource(EntityMapper.ref(this.mob))
                .putData("cause", ProtoValues.str(causeName))
                .putData("health", ProtoValues.num(this.mob.getHealth()))
                .putData("max_health", ProtoValues.num(this.mob.getMaxHealth()))
                .putData("was_following", ProtoValues.bool(this.wasFollowing));
        Entity attacker = cause == null ? null : cause.getEntity();
        if (attacker != null) {
            e.putData("attacker", ProtoValues.str(attacker.getStringUUID()))
                    .putData("attacker_type", ProtoValues.str(EntityMapper.typeId(attacker)));
        }
        ServerEvents.emit(e);
        // Protocolo 1.9 (§22.4/§22.5): mesmo instante e mesma causa; o jogo passa a segurar o companheiro.
        CompanionControl.downed(this.mob, causeName, cause);
    }

    // ------------------------------------------------------------------ tick

    /**
     * Antes do controlador (para comer o minério jogado antes que ele o guarde): ferido ou desligado,
     * come os minérios que um jogador jogou a até 3 m.
     */
    void eatThrown(ServerLevel level) {
        if (!this.wantsCure() || !this.mob.isAlive()) {
            return;
        }
        AABB box = this.mob.getBoundingBox().inflate(THROWN_RADIUS, 2.0, THROWN_RADIUS);
        List<ItemEntity> items = level.getEntitiesOfClass(ItemEntity.class, box,
                e -> e.isAlive() && !e.getItem().isEmpty() && !e.hasPickUpDelay() && e.getOwner() instanceof Player
                        && isCure(e.getItem()) && e.distanceToSqr(this.mob) <= THROWN_RADIUS * THROWN_RADIUS);
        for (ItemEntity it : items) {
            if (!this.wantsCure()) {
                return;
            }
            ItemStack stack = it.getItem();
            int k = cureIndex(stack);
            int eaten = this.eat(level, stack.getItem(), cures().get(k).units(), stack.getCount(), SOURCE_GIVEN, it.getOwner());
            if (eaten <= 0) {
                continue;
            }
            this.mob.take(it, eaten);
            ItemStack rest = stack.copyWithCount(stack.getCount() - eaten);
            if (rest.isEmpty()) {
                it.discard();
            } else {
                it.setItem(rest);
            }
        }
    }

    /** A cada tick do servidor: recarga e religar (desligado), "inicializando" e comer da mochila (ligado). */
    void tick(ServerLevel level) {
        long now = this.now();
        switch (this.mob.getPowerState()) {
            case CompanionEntity.POWER_OFF -> {
                if ((now - this.mob.getPowerSince()) % 20L == 0L) {
                    this.mob.heal(this.mob.getMaxHealth() * REBOOT_AT * 20.0F / RECHARGE_TICKS);
                }
                if (this.mob.getHealth() >= this.mob.getMaxHealth() * REBOOT_AT) {
                    this.beginBoot(level, now);
                }
            }
            case CompanionEntity.POWER_BOOTING -> {
                if (now - this.mob.getPowerSince() >= BOOT_TICKS) {
                    this.finishBoot(level, now);
                }
            }
            default -> {
                this.recover(now);
                this.autoEat(level, now);
            }
        }
    }

    /** Ferido e fora de combate: a vida volta devagar, como a de um jogador alimentado (o minério continua sendo o rápido). */
    private void recover(long now) {
        if (now - this.lastDamageAt >= REST_TICKS && now % REST_HEAL_INTERVAL == 0L
                && this.mob.getHealth() < this.mob.getMaxHealth()) {
            this.mob.heal(1.0F);
        }
    }

    private void beginBoot(ServerLevel level, long now) {
        this.mob.setPowerState(CompanionEntity.POWER_BOOTING, now);
        this.mob.playSound(SoundEvents.BEACON_ACTIVATE, 0.8F, 1.4F);
        level.sendParticles(ParticleTypes.ELECTRIC_SPARK, this.mob.getX(), this.mob.getEyeY(), this.mob.getZ(),
                10, 0.3, 0.2, 0.3, 0.05);
    }

    private void finishBoot(ServerLevel level, long now) {
        this.mob.setPowerState(CompanionEntity.POWER_ON, now);
        boolean resumed = false;
        if (this.wasFollowing) {
            Entity owner = this.mob.getOwner();
            if (owner != null && owner.isAlive() && owner.level() == this.mob.level()) {
                this.mob.controller().follow(owner, CompanionController.DEFAULT_FOLLOW_MIN,
                        CompanionController.DEFAULT_FOLLOW_MAX, 1.0);
                resumed = true;
            }
        }
        this.wasFollowing = false;
        Event.Builder e = Event.newBuilder()
                .setType(REBOOTED)
                .setTimestampMs(System.currentTimeMillis())
                .setSource(EntityMapper.ref(this.mob))
                .putData("health", ProtoValues.num(this.mob.getHealth()))
                .putData("max_health", ProtoValues.num(this.mob.getMaxHealth()))
                .putData("following", ProtoValues.bool(resumed));
        ServerEvents.emit(e);
        // Protocolo 1.9: recovered + control_restored. TODO(fase-8, minecraft): a §22.5 diz que a ordem anterior não é
        // retomada sozinha, mas o religar do 1.6 volta a seguir o dono (rebooted.following); decidir se o 1.9 desliga isso.
        CompanionControl.recovered(this.mob);
    }

    // ------------------------------------------------------------------ comer

    /** Ferido (ou desligado/inicializando, sempre abaixo da vida máxima). */
    boolean wantsCure() {
        return this.mob.getHealth() < this.mob.getMaxHealth();
    }

    /**
     * Agachado + clique com minério: ferido → come na hora (o necessário da pilha; no criativo o jogador
     * não perde nada). true se comeu algo.
     */
    boolean feedFromPlayer(ServerLevel level, Player player, ItemStack held) {
        int k = cureIndex(held);
        if (k < 0 || !this.wantsCure()) {
            return false;
        }
        int eaten = this.eat(level, held.getItem(), cures().get(k).units(), held.getCount(), SOURCE_GIVEN, player);
        if (eaten > 0 && !player.hasInfiniteMaterials()) {
            held.shrink(eaten);
        }
        return eaten > 0;
    }

    /**
     * Come até {@code available} itens enquanto estiver ferido: cura, efeitos (faísca, coração, "zap"),
     * expressão {@code love} e o evento {@code companion.healed}. Devolve quantos comeu.
     */
    private int eat(ServerLevel level, Item item, int units, int available, String source, Entity from) {
        float max = this.mob.getMaxHealth();
        float before = this.mob.getHealth();
        boolean netherite = item == Items.NETHERITE_INGOT || item == Items.NETHERITE_SCRAP;
        int eaten = 0;
        while (eaten < available && this.mob.getHealth() < max) {
            this.mob.heal(max * units * UNIT);
            eaten++;
        }
        if (eaten <= 0) {
            return 0;
        }
        if (netherite) {
            this.mob.addEffect(new MobEffectInstance(MobEffects.RESISTANCE, 30 * 20, 0));
        }
        this.mob.playSound(SoundEvents.RESPAWN_ANCHOR_CHARGE, 0.6F, 1.6F);
        level.sendParticles(ParticleTypes.ELECTRIC_SPARK, this.mob.getX(), this.mob.getEyeY(), this.mob.getZ(),
                12, 0.3, 0.3, 0.3, 0.05);
        level.sendParticles(ParticleTypes.HEART, this.mob.getX(), this.mob.getY() + this.mob.getBbHeight() + 0.3,
                this.mob.getZ(), 2, 0.3, 0.1, 0.3, 0.0);
        this.mob.face().onHealed();

        Event.Builder e = Event.newBuilder()
                .setType(HEALED)
                .setTimestampMs(System.currentTimeMillis())
                .setSource(EntityMapper.ref(this.mob))
                .putData("item", ProtoValues.str(BuiltInRegistries.ITEM.getKey(item).toString()))
                .putData("count", ProtoValues.integer(eaten))
                .putData("amount", ProtoValues.num(this.mob.getHealth() - before))
                .putData("health", ProtoValues.num(this.mob.getHealth()))
                .putData("max_health", ProtoValues.num(max))
                .putData("source", ProtoValues.str(source))
                .putData("powered", ProtoValues.bool(!this.mob.isPoweredOff()));
        if (from != null) {
            e.putData("from", ProtoValues.str(from.getStringUUID()));
        }
        ServerEvents.emit(e);
        return eaten;
    }

    /** Ligado, vida &lt; 40% e fora de combate: come um item da mochila (o plano mais barato que resolva). */
    private void autoEat(ServerLevel level, long now) {
        if (--this.eatCooldown > 0) {
            return;
        }
        this.eatCooldown = EAT_INTERVAL;
        float max = this.mob.getMaxHealth();
        float missing = max * LOW_HEALTH - this.mob.getHealth();
        if (missing <= 0.0F || this.inCombat(level, now)) {
            return;
        }
        SimpleContainer backpack = this.mob.getBackpack();
        List<Cure> list = cures();
        int[] counts = new int[list.size()];
        boolean any = false;
        for (int i = 0; i < backpack.getContainerSize(); i++) {
            ItemStack s = backpack.getItem(i);
            int k = cureIndex(s);
            if (k >= 0) {
                counts[k] += s.getCount();
                any = true;
            }
        }
        if (!any) {
            return;
        }
        int need = Math.max(1, (int) Math.ceil(missing / max / UNIT - 1.0E-4));
        int k = choose(counts, need);
        if (k < 0) {
            return;
        }
        Item item = list.get(k).item();
        for (int i = 0; i < backpack.getContainerSize(); i++) {
            if (backpack.getItem(i).is(item)) {
                backpack.removeItem(i, 1);
                this.eat(level, item, list.get(k).units(), 1, SOURCE_BACKPACK, null);
                return;
            }
        }
    }

    /**
     * Qual cura comer agora: o conjunto de menor valor total que chega a {@code need} unidades ("o menor
     * que resolva": não gasta diamante quando três carvões bastam), começando pelo maior item desse
     * conjunto; se nada chega lá, o maior disponível. -1 se não há cura.
     */
    static int choose(int[] counts, int need) {
        List<Cure> list = cures();
        int cap = need + 20;
        int[] last = new int[cap + 1];
        int[] prev = new int[cap + 1];
        Arrays.fill(last, -2);
        last[0] = -1;
        int biggest = -1;
        for (int k = 0; k < list.size(); k++) {
            if (counts[k] <= 0) {
                continue;
            }
            int u = list.get(k).units();
            if (biggest < 0 || u > list.get(biggest).units()) {
                biggest = k;
            }
            int copies = Math.min(counts[k], need / u + 1);
            for (int rep = 0; rep < copies; rep++) {
                for (int s = cap - u; s >= 0; s--) {
                    if (last[s] != -2 && last[s + u] == -2) {
                        last[s + u] = k;
                        prev[s + u] = s;
                    }
                }
            }
        }
        if (biggest < 0) {
            return -1;
        }
        for (int s = need; s <= cap; s++) {
            if (last[s] < 0) {
                continue;
            }
            int pick = -1;
            for (int t = s; t > 0; t = prev[t]) {
                int k = last[t];
                if (pick < 0 || list.get(k).units() > list.get(pick).units()) {
                    pick = k;
                }
            }
            return pick;
        }
        return biggest;
    }

    private boolean inCombat(ServerLevel level, long now) {
        if (now - this.lastDamageAt < COMBAT_GRACE_TICKS) {
            return true;
        }
        if ("attack".equals(this.mob.controller().currentAction())) {
            return true;
        }
        AABB box = this.mob.getBoundingBox().inflate(8.0);
        return !level.getEntitiesOfClass(Mob.class, box,
                m -> m.isAlive() && m instanceof Enemy && m.getTarget() == this.mob).isEmpty();
    }

    private long now() {
        return this.mob.level().getGameTime();
    }
}
