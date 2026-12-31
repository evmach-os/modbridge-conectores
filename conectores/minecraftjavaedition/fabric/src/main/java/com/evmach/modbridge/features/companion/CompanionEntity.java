package com.evmach.modbridge.features.companion;

import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.UUID;
import com.evmach.modbridge.features.util.ProtoValues;
import com.evmach.modbridge.protocol.v1.Value;
import com.evmach.modbridge.server.AnimatedEntity;
import com.evmach.modbridge.server.ItemKinds;
import com.evmach.modbridge.server.OwnedEntity;
import com.evmach.modbridge.server.relay.RelayServer;
import net.minecraft.core.component.DataComponents;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.network.syncher.EntityDataAccessor;
import net.minecraft.network.syncher.EntityDataSerializers;
import net.minecraft.network.syncher.SynchedEntityData;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.world.InteractionHand;
import net.minecraft.world.InteractionResult;
import net.minecraft.world.SimpleContainer;
import net.minecraft.world.damagesource.DamageSource;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.EntityType;
import net.minecraft.world.entity.EquipmentSlot;
import net.minecraft.world.entity.Mob;
import net.minecraft.world.entity.PathfinderMob;
import net.minecraft.resources.Identifier;
import net.minecraft.world.entity.ai.attributes.AttributeModifier;
import net.minecraft.world.entity.ai.attributes.AttributeSupplier;
import net.minecraft.world.entity.ai.attributes.Attributes;
import net.minecraft.world.entity.ai.goal.FloatGoal;
import net.minecraft.world.level.pathfinder.PathType;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.equipment.Equippable;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.storage.ValueInput;
import net.minecraft.world.level.storage.ValueOutput;

/**
 * O companheiro "player 2". IA vanilla vazia (só boiar na água): todo comportamento vem do
 * {@link CompanionController}, que executa a ação atual pedida pela API a cada tick.
 */
public class CompanionEntity extends PathfinderMob implements AnimatedEntity, OwnedEntity {
    public static final int BACKPACK_SIZE = 36;

    /** Modos de animação sincronizados (iguais a {@link CompanionAnimationSpecs.LoopMode#ordinal()}). */
    public static final int MODE_ONCE = 0;
    public static final int MODE_LOOP = 1;
    public static final int MODE_HOLD = 2;

    private static final EntityDataAccessor<String> DATA_ANIM_NAME =
            SynchedEntityData.defineId(CompanionEntity.class, EntityDataSerializers.STRING);
    private static final EntityDataAccessor<Long> DATA_ANIM_START =
            SynchedEntityData.defineId(CompanionEntity.class, EntityDataSerializers.LONG);
    private static final EntityDataAccessor<Integer> DATA_ANIM_MODE =
            SynchedEntityData.defineId(CompanionEntity.class, EntityDataSerializers.INT);
    private static final EntityDataAccessor<Integer> DATA_ANIM_DURATION =
            SynchedEntityData.defineId(CompanionEntity.class, EntityDataSerializers.INT);

    // Protocolo 1.6: aparência (expressão da viseira e antena) e vida (desligado em vez de morrer).
    // Sincronizados: outros jogadores com o mod veem igual. Sempre DEPOIS dos campos acima (ids em ordem).
    private static final EntityDataAccessor<String> DATA_FACE =
            SynchedEntityData.defineId(CompanionEntity.class, EntityDataSerializers.STRING);
    private static final EntityDataAccessor<Long> DATA_FACE_SINCE =
            SynchedEntityData.defineId(CompanionEntity.class, EntityDataSerializers.LONG);
    private static final EntityDataAccessor<Long> DATA_FACE_UNTIL =
            SynchedEntityData.defineId(CompanionEntity.class, EntityDataSerializers.LONG);
    private static final EntityDataAccessor<Integer> DATA_ANTENNA =
            SynchedEntityData.defineId(CompanionEntity.class, EntityDataSerializers.INT);
    private static final EntityDataAccessor<Integer> DATA_POWER =
            SynchedEntityData.defineId(CompanionEntity.class, EntityDataSerializers.INT);
    private static final EntityDataAccessor<Long> DATA_POWER_SINCE =
            SynchedEntityData.defineId(CompanionEntity.class, EntityDataSerializers.LONG);
    /** Cor do corpo (CompanionExpression.skin): "" = padrão, senão um de {@link CompanionSkins#SKINS}. Sincronizada. */
    private static final EntityDataAccessor<String> DATA_SKIN =
            SynchedEntityData.defineId(CompanionEntity.class, EntityDataSerializers.STRING);

    /**
     * Versão do conjunto de dados sincronizados acima (os ids DATA_*). O cliente manda no handshake do relé
     * ({@code McClientHello.extra["companion_data"]}); o servidor não manda o companheiro a um cliente com versão
     * menor (ele cairia ao receber um id que não conhece). 1 = protocolo 1.6 (expressão, antena, energia; o padrão
     * de quem não manda) e 2 = + cor do corpo (DATA_SKIN). Aumente ao acrescentar um DATA_*.
     */
    public static final int SYNCED_DATA_VERSION = 2;
    /** Chave de {@link #SYNCED_DATA_VERSION} no {@code McClientHello.extra}. */
    public static final String SYNCED_DATA_KEY = "companion_data";

    /** Estados de energia (protocolo 1.6): ligado, desligado (vida chegou a 0), inicializando (religando). */
    public static final int POWER_ON = 0;
    public static final int POWER_OFF = 1;
    public static final int POWER_BOOTING = 2;

    private static final String TAG_OWNER = "ModBridgeOwner";
    private static final String TAG_VARIANT = "ModBridgeVariant";
    private static final String TAG_BACKPACK = "ModBridgeBackpack";
    private static final String TAG_LAST_ITEM = "ModBridgeLastItem";
    private static final String TAG_POWER = "ModBridgePower";
    private static final String TAG_POWER_SINCE = "ModBridgePowerSince";
    private static final String TAG_WAS_FOLLOWING = "ModBridgeWasFollowing";
    private static final String TAG_ANTENNA = "ModBridgeAntenna";
    private static final String TAG_SKIN = "ModBridgeSkin";

    /** Nomes de slot do protocolo 1.4 (CompanionEquip.slot e companion.item_received.slot). */
    public static final String SLOT_MAIN = "main";
    public static final String SLOT_OFF = "off";
    public static final String SLOT_HEAD = "head";
    public static final String SLOT_CHEST = "chest";
    public static final String SLOT_LEGS = "legs";
    public static final String SLOT_FEET = "feet";
    public static final String SLOT_BACKPACK = "backpack";

    /** Armadura, na ordem de InventoryState.armor. */
    public static final EquipmentSlot[] ARMOR_SLOTS = {
            EquipmentSlot.HEAD, EquipmentSlot.CHEST, EquipmentSlot.LEGS, EquipmentSlot.FEET,
    };
    /** Slots de equipamento que o companheiro usa (mãos + armadura). */
    private static final EquipmentSlot[] EQUIPMENT_SLOTS = {
            EquipmentSlot.MAINHAND, EquipmentSlot.OFFHAND,
            EquipmentSlot.HEAD, EquipmentSlot.CHEST, EquipmentSlot.LEGS, EquipmentSlot.FEET,
    };

    /** Resultado de guardar uma pilha: quantos entraram, onde (nome do slot), se equipou e o que sobrou. */
    public record Stored(int count, String slot, boolean equipped, ItemStack remainder) {
    }

    /** Resultado de {@link #equipItem}. */
    public enum EquipStatus { OK, NOT_CARRIED, INCOMPATIBLE, NO_SPACE }

    public record EquipResult(EquipStatus status, EquipmentSlot slot) {
    }

    private final SimpleContainer backpack = new SimpleContainer(BACKPACK_SIZE);
    /** O que ele pode quebrar (regra única: blocos do jogador, construções, zonas protegidas). Só em memória. */
    private CompanionBreakRules breakRules;
    /** Último item coletado/recebido ("give" sem item entrega este, se ele ainda carregar). */
    private Item lastCollected;
    /** O que ele segurava antes de um trabalho com ferramenta (só em memória; {@link #restoreWeapon} devolve). */
    private Item workHeld;
    private boolean workHeldSaved;
    private UUID ownerId;
    private String variant = "";
    private CompanionController controller;
    // Protocolo 1.6 (só no servidor): expressões e vida.
    private CompanionFace face;
    private CompanionVitals vitals;
    // Protocolo 1.9 (só no servidor): companion.lost.
    private CompanionLostWatch lostWatch;
    /** Dano em andamento (dentro de hurtServer): setHealth(<= 0) por ele desliga em vez de matar. */
    private DamageSource hurtSource;
    private DamageSource pendingShutdown;

    // Só no cliente: animação anterior, para a transição suave (crossfade) no renderer.
    private String clientAnimName = "";
    private long clientAnimStart;
    private int clientAnimMode;
    private int clientAnimDuration;
    private String prevAnimName = "";
    private long prevAnimStart;
    private int prevAnimMode;
    private int prevAnimDuration;
    private long animChangedAt = Long.MIN_VALUE / 2;

    public CompanionEntity(EntityType<? extends CompanionEntity> type, Level level) {
        super(type, level);
        this.setPersistenceRequired();
        this.setCanPickUpLoot(false);
        this.getNavigation().setCanFloat(true);
        // Onde pisar: chão firme antes de água (só nada se não houver caminho por terra) e longe de blocos que dão
        // dano. -1 = nunca passa; quanto maior, mais ele evita (o padrão de um mob é 8 na água).
        this.setPathfindingMalus(PathType.WATER, 24.0F);
        this.setPathfindingMalus(PathType.WATER_BORDER, 6.0F);
        this.setPathfindingMalus(PathType.LAVA, -1.0F);
        this.setPathfindingMalus(PathType.FIRE, -1.0F);                 // fogo, magma, fogueira acesa
        this.setPathfindingMalus(PathType.FIRE_IN_NEIGHBOR, 16.0F);
        this.setPathfindingMalus(PathType.DAMAGING, -1.0F);             // cacto, arbusto de frutas, rosa de wither
        this.setPathfindingMalus(PathType.DAMAGING_IN_NEIGHBOR, 12.0F);
        this.setPathfindingMalus(PathType.DAMAGE_CAUTIOUS, 10.0F);       // espeleotema pontudo e afins
        this.setPathfindingMalus(PathType.POWDER_SNOW, -1.0F);
        this.setPathfindingMalus(PathType.ON_TOP_OF_POWDER_SNOW, 12.0F);
        this.setPathfindingMalus(PathType.STICKY, 8.0F);                 // mel
    }

    public static AttributeSupplier.Builder createAttributes() {
        return Mob.createMobAttributes()
                .add(Attributes.MAX_HEALTH, 40.0)
                .add(Attributes.MOVEMENT_SPEED, 0.3)
                .add(Attributes.ATTACK_DAMAGE, 4.0)
                .add(Attributes.ATTACK_KNOCKBACK, 0.4)
                .add(Attributes.FOLLOW_RANGE, 48.0)
                .add(Attributes.ARMOR, 2.0)
                .add(Attributes.SAFE_FALL_DISTANCE, 5.0)
                // Mineração com a fórmula do jogador (eficiência da ferramenta entra por MINING_EFFICIENCY).
                .add(Attributes.MINING_EFFICIENCY, 0.0)
                .add(Attributes.BLOCK_BREAK_SPEED, 1.0)
                .add(Attributes.SUBMERGED_MINING_SPEED, 0.2);
    }

    // ------------------------------------------------------------------ IA

    @Override
    protected void registerGoals() {
        this.goalSelector.addGoal(0, new FloatGoal(this));
    }

    @Override
    protected void customServerAiStep(ServerLevel level) {
        super.customServerAiStep(level);
        // Protocolo 1.6: ferido, come o minério jogado antes que o controlador o guarde na mochila.
        this.vitals().eatThrown(level);
        this.controller().tick(level);
    }

    @Override
    public void tick() {
        super.tick();
        if (!this.level().isClientSide() && this.isAlive()) {
            CompanionRegistry.track(this);
        }
        if (this.level() instanceof ServerLevel serverLevel && this.isAlive() && !this.isRemoved()) {
            if (this.isPoweredOff()) {
                // Protocolo 1.6: desligado não há IA (isImmobile pula serverAiStep), mas o controlador continua
                // tickando — ele vê isPoweredOff() e encerra a ação em andamento (reason "shutdown") — e os
                // minérios jogados perto curam.
                this.vitals().eatThrown(serverLevel);
                this.controller().tick(serverLevel);
                this.getNavigation().stop();
            }
            this.vitals().tick(serverLevel);
            this.face().tick();
            if (this.lostWatch == null) {
                this.lostWatch = new CompanionLostWatch(this);
            }
            this.lostWatch.tick();
        }
    }

    /** Regras do que ele pode quebrar ({@link CompanionBreakRules}; só no servidor). */
    CompanionBreakRules breakRules() {
        if (this.breakRules == null) {
            this.breakRules = new CompanionBreakRules(this);
        }
        return this.breakRules;
    }

    /** Controlador de ações (só no servidor). */
    public CompanionController controller() {
        if (this.controller == null) {
            this.controller = new CompanionController(this);
        }
        return this.controller;
    }

    // ------------------------------------------------------------------ persistência / despawn

    @Override
    public boolean removeWhenFarAway(double distSqr) {
        return false;
    }

    @Override
    public boolean requiresCustomPersistence() {
        return true;
    }

    @Override
    public boolean canBeLeashed() {
        return false;
    }

    @Override
    protected boolean canShearEquipment(Player player) {
        return false;
    }

    @Override
    protected void addAdditionalSaveData(ValueOutput output) {
        super.addAdditionalSaveData(output);
        if (this.ownerId != null) {
            output.putString(TAG_OWNER, this.ownerId.toString());
        }
        if (!this.variant.isEmpty()) {
            output.putString(TAG_VARIANT, this.variant);
        }
        this.backpack.storeAsItemList(output.list(TAG_BACKPACK, ItemStack.CODEC));
        if (this.lastCollected != null) {
            output.putString(TAG_LAST_ITEM, BuiltInRegistries.ITEM.getKey(this.lastCollected).toString());
        }
        // Protocolo 1.6: desligado continua desligado depois de recarregar o mundo; a antena fica como o script deixou.
        output.putInt(TAG_POWER, this.getPowerState());
        output.putLong(TAG_POWER_SINCE, this.getPowerSince());
        output.putBoolean(TAG_WAS_FOLLOWING, this.vitals != null && this.vitals.wasFollowing());
        output.putString(TAG_ANTENNA, CompanionFace.antennaName(this.getAntennaMode()));
        if (!this.getSkin().isEmpty()) {
            output.putString(TAG_SKIN, this.getSkin());
        }
    }

    @Override
    protected void readAdditionalSaveData(ValueInput input) {
        super.readAdditionalSaveData(input);
        this.ownerId = input.getString(TAG_OWNER).map(CompanionEntity::parseUuid).orElse(null);
        this.variant = input.getStringOr(TAG_VARIANT, "");
        this.backpack.clearContent();
        input.list(TAG_BACKPACK, ItemStack.CODEC).ifPresent(this.backpack::fromItemList);
        this.lastCollected = input.getString(TAG_LAST_ITEM).map(CompanionEntity::parseItem).orElse(null);
        int power = input.getIntOr(TAG_POWER, POWER_ON);
        this.getEntityData().set(DATA_POWER, power == POWER_OFF || power == POWER_BOOTING ? power : POWER_ON);
        this.getEntityData().set(DATA_POWER_SINCE, input.getLongOr(TAG_POWER_SINCE, 0L));
        this.vitals().setWasFollowing(input.getBooleanOr(TAG_WAS_FOLLOWING, false));
        this.getEntityData().set(DATA_ANTENNA, Math.max(CompanionFace.ANTENNA_OFF,
                CompanionFace.antennaMode(input.getStringOr(TAG_ANTENNA, "off"))));
        this.getEntityData().set(DATA_SKIN, CompanionSkins.normalize(input.getStringOr(TAG_SKIN, "")));
    }

    private static Item parseItem(String id) {
        Identifier key = Identifier.tryParse(id);
        return key != null && BuiltInRegistries.ITEM.containsKey(key) ? BuiltInRegistries.ITEM.getValue(key) : null;
    }

    private static UUID parseUuid(String s) {
        try {
            return UUID.fromString(s);
        } catch (IllegalArgumentException e) {
            return null;
        }
    }

    @Override
    protected void dropCustomDeathLoot(ServerLevel level, DamageSource source, boolean killedByPlayer) {
        // Tudo o que o companheiro carrega é do jogador: sempre cai no chão ao morrer.
        this.dropCarriedItems(level);
        super.dropCustomDeathLoot(level, source, killedByPlayer);
    }

    /** Solta as mãos, a armadura e a mochila no chão. Devolve quantas pilhas caíram. */
    public int dropCarriedItems(ServerLevel level) {
        int dropped = 0;
        for (EquipmentSlot slot : EQUIPMENT_SLOTS) {
            ItemStack stack = this.getItemBySlot(slot);
            if (!stack.isEmpty()) {
                this.spawnAtLocation(level, stack.copy());
                this.setItemSlot(slot, ItemStack.EMPTY);
                dropped++;
            }
        }
        for (ItemStack stack : this.backpack.removeAllItems()) {
            if (!stack.isEmpty()) {
                this.spawnAtLocation(level, stack);
                dropped++;
            }
        }
        return dropped;
    }

    // ------------------------------------------------------------------ vida: desligar em vez de morrer (protocolo 1.6)

    /**
     * Dano: marca o dano em andamento para {@link #setHealth} transformar "vida 0" em desligar (sem som de
     * morte, sem drop, sem {@code entity.died}); void e {@code /kill} (tag {@code bypasses_invulnerability})
     * continuam matando de verdade.
     */
    @Override
    public boolean hurtServer(ServerLevel level, DamageSource source, float amount) {
        DamageSource outer = this.hurtSource;
        this.hurtSource = source;
        boolean hurt;
        try {
            hurt = super.hurtServer(level, source, amount);
        } finally {
            this.hurtSource = outer;
        }
        if (hurt) {
            this.vitals().onDamaged();
            if (!this.isPoweredOff()) {
                this.face().onHurt();
            }
        }
        DamageSource cause = this.pendingShutdown;
        if (cause != null && outer == null) {
            this.pendingShutdown = null;
            this.vitals().shutDown(level, cause);
        }
        return hurt;
    }

    @Override
    public void setHealth(float health) {
        // (chamado também no construtor de LivingEntity, antes dos campos: hurtSource ainda é null)
        if (health <= 0.0F && this.hurtSource != null && !CompanionVitals.bypasses(this.hurtSource)
                && !this.level().isClientSide()) {
            super.setHealth(CompanionVitals.MIN_HEALTH);
            this.pendingShutdown = this.hurtSource;
            return;
        }
        super.setHealth(health);
    }

    /** Rede de segurança: um die() por dano comum (fora de hurtServer) também desliga em vez de matar. */
    @Override
    public void die(DamageSource source) {
        if (this.level() instanceof ServerLevel level && !this.isRemoved() && !CompanionVitals.bypasses(source)) {
            if (this.getHealth() < CompanionVitals.MIN_HEALTH) {
                super.setHealth(CompanionVitals.MIN_HEALTH);
            }
            this.vitals().shutDown(level, source);
            return;
        }
        super.die(source);
    }

    /** Desligado: invulnerável a tudo, menos ao que ignora invulnerabilidade (void, /kill). */
    @Override
    public boolean isInvulnerableTo(ServerLevel level, DamageSource source) {
        if (this.isPoweredOff() && !CompanionVitals.bypasses(source)) {
            return true;
        }
        return super.isInvulnerableTo(level, source);
    }

    /** Desligado: os monstros perdem o alvo e não miram nele (Mob#getTarget passa por canAttack → isto). */
    @Override
    public boolean canBeSeenAsEnemy() {
        return !this.isPoweredOff() && super.canBeSeenAsEnemy();
    }

    /** Desligado: sem IA nem movimento próprio (como dormindo); o tick chama o controlador à parte. */
    @Override
    protected boolean isImmobile() {
        return super.isImmobile() || this.isPoweredOff();
    }

    // ------------------------------------------------------------------ interação

    /**
     * Clique direito do jogador. Agachado e com um item na mão: a pilha inteira passa para o
     * companheiro (no criativo, uma cópia), que equipa sozinho ({@code companion.item_received},
     * source "click"). Agachado com a mão vazia (outro jogador) e clique normal: {@code companion.interact}, como antes
     * (se ele não tiver espaço para o item, também vira {@code companion.interact}, com
     * {@code inventory_full = true}). O DONO agachado com a mão vazia abre a mochila
     * ({@link CompanionBackpackMenu}), sem companion.interact; em pé, clicar pelas costas dele também abre (raro: seguindo,
     * ele olha para o dono).
     */
    @Override
    protected InteractionResult mobInteract(Player player, InteractionHand hand) {
        if (this.level() instanceof ServerLevel level) {
            ItemStack held = player.getItemInHand(hand);
            boolean full = false;
            boolean owner = player.getUUID().equals(this.ownerId);
            if (owner && this.isAlive() && (player.isShiftKeyDown() ? held.isEmpty() : this.isBehind(player))) {
                CompanionBackpackMenu.open(player, this);
                return InteractionResult.SUCCESS;
            }
            if (player.isShiftKeyDown() && !held.isEmpty() && this.isAlive()) {
                // Protocolo 1.6: minério para quem está ferido (ou desligado) vira vida na hora
                // (companion.healed); o que sobrar da pilha vai para a mochila como antes. Desligado, ele
                // só aceita minério (o resto fica com o jogador).
                boolean ate = this.vitals().feedFromPlayer(level, player, held);
                if (ate && (held.isEmpty() || this.isPoweredOff() || player.hasInfiniteMaterials())) {
                    return InteractionResult.SUCCESS;
                }
                if (!this.isPoweredOff()) {
                    if (this.receiveFromPlayer(player, held)) {
                        return InteractionResult.SUCCESS;
                    }
                    if (ate) {
                        return InteractionResult.SUCCESS;
                    }
                    full = true;
                }
            }
            CompanionEvents.interact(player, this, hand, full);
        }
        return InteractionResult.SUCCESS;
    }

    /** O jogador está atrás dele (nos 120° das costas, onde fica a mochila)? Pelo corpo, não pela cabeça. */
    private boolean isBehind(Player player) {
        double yaw = Math.toRadians(this.yBodyRot);
        double dx = player.getX() - this.getX();
        double dz = player.getZ() - this.getZ();
        double length = Math.sqrt(dx * dx + dz * dz);
        return length > 1.0E-3 && (-Math.sin(yaw) * dx + Math.cos(yaw) * dz) / length < -0.5;
    }

    /** Recebe a pilha da mão do jogador (sem tirar dele no criativo). false se nada coube. */
    private boolean receiveFromPlayer(Player player, ItemStack held) {
        String id = CompanionEvents.itemId(held);
        Stored stored = this.receiveItem(held);
        if (stored.count() <= 0) {
            return false;
        }
        if (!player.hasInfiniteMaterials()) {
            held.shrink(stored.count());
        }
        this.controller().onItemReceived();
        CompanionEvents.itemReceived(this, player, id, stored.count(), CompanionEvents.SOURCE_CLICK, stored.slot(),
                stored.equipped());
        return true;
    }

    // ------------------------------------------------------------------ dono / variante

    public UUID getOwnerId() {
        return this.ownerId;
    }

    @Override
    public UUID modbridgeOwnerId() {
        return this.ownerId;
    }

    // ------------------------------------------------------------------ multiplayer

    /**
     * Rastreamento de entidades ({@code ChunkMap.TrackedEntity#updatePlayer}): o companheiro só é
     * pareado/enviado a clientes que completaram o handshake do relé com o mesmo id numérico de
     * {@code modbridge:companion} (um cliente sem o mod não conhece o tipo e seria desconectado).
     * Quando o handshake termina depois, o relé reavalia o rastreamento do jogador e o pareia.
     */
    @Override
    public boolean broadcastToPlayer(ServerPlayer player) {
        return super.broadcastToPlayer(player) && RelayServer.companionVisibleTo(player);
    }

    public void setOwnerId(UUID ownerId) {
        this.ownerId = ownerId;
    }

    /** Dono, se estiver carregado em algum nível do servidor. */
    public Entity getOwner() {
        if (this.ownerId == null || !(this.level() instanceof ServerLevel serverLevel)) {
            return null;
        }
        Player player = serverLevel.getServer().getPlayerList().getPlayer(this.ownerId);
        if (player != null) {
            return player;
        }
        for (ServerLevel level : serverLevel.getServer().getAllLevels()) {
            Entity e = level.getEntity(this.ownerId);
            if (e != null) {
                return e;
            }
        }
        return null;
    }

    public String getVariant() {
        return this.variant;
    }

    public void setVariant(String variant) {
        this.variant = variant == null ? "" : variant;
    }

    // ------------------------------------------------------------------ inventário (equipamento + mochila)

    public SimpleContainer getBackpack() {
        return this.backpack;
    }

    /** Nome do slot no protocolo ("main", "off", "head", "chest", "legs", "feet"). */
    public static String slotName(EquipmentSlot slot) {
        return switch (slot) {
            case MAINHAND -> SLOT_MAIN;
            case OFFHAND -> SLOT_OFF;
            case HEAD -> SLOT_HEAD;
            case CHEST -> SLOT_CHEST;
            case LEGS -> SLOT_LEGS;
            case FEET -> SLOT_FEET;
            default -> slot.getName();
        };
    }

    /** Slot pelo nome do protocolo (aceita também mainhand/offhand e helmet/chestplate/leggings/boots); null se desconhecido. */
    public static EquipmentSlot slotByName(String name) {
        if (name == null) {
            return null;
        }
        return switch (name.trim().toLowerCase(Locale.ROOT)) {
            case "main", "mainhand", "main_hand", "hand" -> EquipmentSlot.MAINHAND;
            case "off", "offhand", "off_hand" -> EquipmentSlot.OFFHAND;
            case "head", "helmet" -> EquipmentSlot.HEAD;
            case "chest", "chestplate" -> EquipmentSlot.CHEST;
            case "legs", "leggings" -> EquipmentSlot.LEGS;
            case "feet", "boots" -> EquipmentSlot.FEET;
            default -> null;
        };
    }

    /** Arma corpo a corpo: espada, machado, lança, maça, tridente (kind "melee" de {@link ItemKinds}). */
    public static boolean isWeapon(ItemStack stack) {
        return !stack.isEmpty() && ItemKinds.of(stack).contains(ItemKinds.MELEE);
    }

    public static boolean isShield(ItemStack stack) {
        return !stack.isEmpty() && ItemKinds.of(stack).contains(ItemKinds.SHIELD);
    }

    /** Slot de armadura do item (cabeça, peito, pernas ou pés), ou null se não é armadura. */
    public static EquipmentSlot armorSlot(ItemStack stack) {
        if (stack.isEmpty() || !ItemKinds.isArmor(stack)) {
            return null;
        }
        Equippable equippable = stack.get(DataComponents.EQUIPPABLE);
        if (equippable == null) {
            return null;
        }
        EquipmentSlot slot = equippable.slot();
        return slot.getType() == EquipmentSlot.Type.HUMANOID_ARMOR ? slot : null;
    }

    /** Dano de ataque do item na mão principal (soma dos modificadores ADD_VALUE de ATTACK_DAMAGE). */
    public static double attackDamage(ItemStack stack) {
        if (stack.isEmpty()) {
            return 0.0;
        }
        double[] sum = {0.0};
        stack.forEachModifier(EquipmentSlot.MAINHAND, (attribute, modifier) -> {
            if (modifier.operation() == AttributeModifier.Operation.ADD_VALUE && attribute.is(Attributes.ATTACK_DAMAGE)) {
                sum[0] += modifier.amount();
            }
        });
        return sum[0];
    }

    /** Defesa do item no slot: ARMOR (+ ARMOR_TOUGHNESS / 100 para desempatar). 0 = não protege. */
    public static double armorValue(ItemStack stack, EquipmentSlot slot) {
        if (stack.isEmpty()) {
            return 0.0;
        }
        double[] sum = {0.0};
        stack.forEachModifier(slot, (attribute, modifier) -> {
            if (modifier.operation() != AttributeModifier.Operation.ADD_VALUE) {
                return;
            }
            if (attribute.is(Attributes.ARMOR)) {
                sum[0] += modifier.amount();
            } else if (attribute.is(Attributes.ARMOR_TOUGHNESS)) {
                sum[0] += modifier.amount() / 100.0;
            }
        });
        return sum[0];
    }

    /** Valor de arma (dano) ou -1 se não é arma: qualquer arma é melhor que mão vazia ou um item comum. */
    private static double weaponValue(ItemStack stack) {
        return isWeapon(stack) ? attackDamage(stack) : -1.0;
    }

    /** Slot natural do item ao equipar com slot "auto": armadura no corpo, escudo na secundária, o resto na mão. */
    public static EquipmentSlot naturalSlot(ItemStack stack) {
        EquipmentSlot armor = armorSlot(stack);
        if (armor != null) {
            return armor;
        }
        return isShield(stack) ? EquipmentSlot.OFFHAND : EquipmentSlot.MAINHAND;
    }

    /** O item pode ir nesse slot: qualquer item nas mãos; nos slots do corpo, só o que é equipável ali. */
    public static boolean compatible(ItemStack stack, EquipmentSlot slot) {
        if (slot == EquipmentSlot.MAINHAND || slot == EquipmentSlot.OFFHAND) {
            return true;
        }
        Equippable equippable = stack.get(DataComponents.EQUIPPABLE);
        return equippable != null && equippable.slot() == slot;
    }

    /**
     * Para onde uma pilha nova iria sozinha: mão principal (arma melhor que a atual), slot do corpo
     * (armadura melhor), mão secundária (escudo, se vazia) ou null (mochila).
     */
    private EquipmentSlot autoSlotFor(ItemStack stack) {
        if (isWeapon(stack)) {
            return attackDamage(stack) > weaponValue(this.getMainHandItem()) ? EquipmentSlot.MAINHAND : null;
        }
        EquipmentSlot armor = armorSlot(stack);
        if (armor != null) {
            return armorValue(stack, armor) > armorValue(this.getItemBySlot(armor), armor) ? armor : null;
        }
        if (isShield(stack) && this.getOffhandItem().isEmpty()) {
            return EquipmentSlot.OFFHAND;
        }
        return null;
    }

    /**
     * Guarda uma pilha recebida/coletada (não altera {@code stack}): arma melhor vai para a mão
     * principal, armadura melhor para o corpo, escudo para a mão secundária vazia (o que estava lá vai
     * para a mochila); o resto vai para a mochila. Uma maçã nunca tira a espada da mão.
     */
    public Stored receiveItem(ItemStack stack) {
        if (stack == null || stack.isEmpty()) {
            return new Stored(0, "", false, ItemStack.EMPTY);
        }
        Item item = stack.getItem();
        ItemStack in = stack.copy();
        int total = in.getCount();
        EquipmentSlot slot = this.autoSlotFor(in);
        if (slot != null && this.putInSlot(slot, in)) {
            this.lastCollected = item;
            return new Stored(total, slotName(slot), true, ItemStack.EMPTY);
        }
        ItemStack remainder = this.backpack.addItem(in);
        int stored = total - remainder.getCount();
        if (stored > 0) {
            this.lastCollected = item;
        }
        return new Stored(stored, SLOT_BACKPACK, false, remainder);
    }

    /** Como {@link #receiveItem}, devolvendo só o que sobrou (vazio se coube tudo). */
    public ItemStack storeItem(ItemStack stack) {
        return this.receiveItem(stack).remainder();
    }

    /** Põe a pilha no slot; o que estava lá vai para a mochila. false (sem mudar nada) se não couber. */
    private boolean putInSlot(EquipmentSlot slot, ItemStack stack) {
        ItemStack current = this.getItemBySlot(slot);
        if (!current.isEmpty()) {
            if (!this.fitsInBackpack(current)) {
                return false;
            }
            this.backpack.addItem(current.copy());
        }
        this.setItemSlot(slot, stack);
        return true;
    }

    /** true se a pilha inteira cabe na mochila. */
    public boolean fitsInBackpack(ItemStack stack) {
        int need = stack.getCount();
        for (ItemStack s : this.backpack.getItems()) {
            if (s.isEmpty()) {
                need -= stack.getMaxStackSize();
            } else if (ItemStack.isSameItemSameComponents(s, stack)) {
                need -= Math.max(0, s.getMaxStackSize() - s.getCount());
            }
            if (need <= 0) {
                return true;
            }
        }
        return need <= 0;
    }

    /** Troca a pilha do índice da mochila com a do slot (o que estava no slot vai para esse índice). */
    public void swapWithBackpack(EquipmentSlot slot, int index) {
        ItemStack fromBackpack = this.backpack.getItem(index);
        ItemStack equipped = this.getItemBySlot(slot);
        this.backpack.setItem(index, equipped.isEmpty() ? ItemStack.EMPTY : equipped);
        this.setItemSlot(slot, fromBackpack);
    }

    /** Põe na mão principal a melhor arma da mochila, se for melhor que a da mão. true se trocou. */
    public boolean equipBestWeapon() {
        int best = -1;
        double bestValue = weaponValue(this.getMainHandItem());
        for (int i = 0; i < this.backpack.getContainerSize(); i++) {
            ItemStack s = this.backpack.getItem(i);
            if (isWeapon(s)) {
                double v = attackDamage(s);
                if (v > bestValue) {
                    best = i;
                    bestValue = v;
                }
            }
        }
        if (best < 0) {
            return false;
        }
        this.swapWithBackpack(EquipmentSlot.MAINHAND, best);
        return true;
    }

    private boolean equipBestArmor(EquipmentSlot slot) {
        int best = -1;
        double bestValue = armorValue(this.getItemBySlot(slot), slot);
        for (int i = 0; i < this.backpack.getContainerSize(); i++) {
            ItemStack s = this.backpack.getItem(i);
            if (armorSlot(s) == slot) {
                double v = armorValue(s, slot);
                if (v > bestValue) {
                    best = i;
                    bestValue = v;
                }
            }
        }
        if (best < 0) {
            return false;
        }
        this.swapWithBackpack(slot, best);
        return true;
    }

    private boolean equipShield() {
        if (!this.getOffhandItem().isEmpty()) {
            return false;
        }
        for (int i = 0; i < this.backpack.getContainerSize(); i++) {
            if (isShield(this.backpack.getItem(i))) {
                this.swapWithBackpack(EquipmentSlot.OFFHAND, i);
                return true;
            }
        }
        return false;
    }

    /** Equipa o melhor da mochila para o slot (mão: arma; secundária: escudo; corpo: armadura). true se mudou. */
    public boolean equipBest(EquipmentSlot slot) {
        return switch (slot) {
            case MAINHAND -> this.equipBestWeapon();
            case OFFHAND -> this.equipShield();
            case HEAD, CHEST, LEGS, FEET -> this.equipBestArmor(slot);
            default -> false;
        };
    }

    /** Equipa sozinho o que carrega: melhor arma, melhor armadura de cada slot e escudo. Mudanças "slot=item". */
    public List<String> autoEquip() {
        List<String> changes = new ArrayList<>();
        for (EquipmentSlot slot : EQUIPMENT_SLOTS) {
            if (this.equipBest(slot)) {
                changes.add(slotName(slot) + "=" + ItemKinds.id(this.getItemBySlot(slot)));
            }
        }
        return changes;
    }

    /**
     * Antes de trocar o que está na mão por uma ferramenta (ou guardar para quebrar com a mão vazia): lembra o que
     * segurava, para {@link #restoreWeapon} devolver no fim. Só a primeira troca de um trabalho conta.
     */
    void rememberHeld() {
        if (!this.workHeldSaved) {
            ItemStack main = this.getMainHandItem();
            this.workHeld = main.isEmpty() ? null : main.getItem();
            this.workHeldSaved = true;
        }
    }

    /**
     * Fim de um trabalho com ferramenta (mineração, escada, mesa): volta à melhor arma que carrega; sem arma, volta
     * a segurar o que segurava antes do trabalho ({@link #rememberHeld}: tocha, bloco...); senão guarda na mochila a
     * ferramenta que ficou na mão (se couber).
     */
    public void restoreWeapon() {
        Item before = this.workHeld;
        boolean saved = this.workHeldSaved;
        this.workHeld = null;
        this.workHeldSaved = false;
        if (this.equipBestWeapon()) {
            return;
        }
        ItemStack main = this.getMainHandItem();
        if (isWeapon(main)) {
            return; // já segura a melhor arma
        }
        if (saved && before != null && !main.is(before)) {
            for (int i = 0; i < this.backpack.getContainerSize(); i++) {
                if (this.backpack.getItem(i).is(before)) {
                    this.swapWithBackpack(EquipmentSlot.MAINHAND, i);
                    return;
                }
            }
        }
        if (saved && before != null && main.is(before)) {
            return;
        }
        if (!main.isEmpty() && ItemKinds.of(main).contains(ItemKinds.TOOL) && this.fitsInBackpack(main)) {
            this.backpack.addItem(main.copy());
            this.setItemSlot(EquipmentSlot.MAINHAND, ItemStack.EMPTY);
        }
    }

    /**
     * Equipa um item que ele carrega. {@code requested} null = slot natural (armadura no corpo, escudo
     * na secundária, o resto na mão principal). O que estava no slot vai para onde o item estava.
     */
    public EquipResult equipItem(Item item, EquipmentSlot requested) {
        if (requested != null && this.getItemBySlot(requested).getItem() == item && !this.getItemBySlot(requested).isEmpty()) {
            return new EquipResult(EquipStatus.OK, requested);
        }
        // Prefere um da mochila (não desarma um slot que já usa o mesmo item).
        int fromIndex = -1;
        for (int i = 0; i < this.backpack.getContainerSize(); i++) {
            ItemStack s = this.backpack.getItem(i);
            if (!s.isEmpty() && s.getItem() == item) {
                fromIndex = i;
                break;
            }
        }
        EquipmentSlot fromSlot = null;
        if (fromIndex < 0) {
            for (EquipmentSlot s : EQUIPMENT_SLOTS) {
                ItemStack worn = this.getItemBySlot(s);
                if (!worn.isEmpty() && worn.getItem() == item) {
                    fromSlot = s;
                    break;
                }
            }
            if (fromSlot == null) {
                return new EquipResult(EquipStatus.NOT_CARRIED, requested);
            }
        }
        ItemStack moving = fromIndex >= 0 ? this.backpack.getItem(fromIndex) : this.getItemBySlot(fromSlot);
        EquipmentSlot target = requested != null ? requested : naturalSlot(moving);
        if (!compatible(moving, target)) {
            return new EquipResult(EquipStatus.INCOMPATIBLE, target);
        }
        if (fromSlot == target) {
            return new EquipResult(EquipStatus.OK, target);
        }
        if (fromIndex >= 0) {
            this.swapWithBackpack(target, fromIndex);
            return new EquipResult(EquipStatus.OK, target);
        }
        ItemStack previous = this.getItemBySlot(target);
        if (previous.isEmpty()) {
            this.setItemSlot(fromSlot, ItemStack.EMPTY);
        } else if (compatible(previous, fromSlot)) {
            this.setItemSlot(fromSlot, previous);
        } else if (this.fitsInBackpack(previous)) {
            this.backpack.addItem(previous.copy());
            this.setItemSlot(fromSlot, ItemStack.EMPTY);
        } else {
            return new EquipResult(EquipStatus.NO_SPACE, target);
        }
        this.setItemSlot(target, moving);
        return new EquipResult(EquipStatus.OK, target);
    }

    /** true se carrega esse item em qualquer lugar (mãos, armadura, mochila); null = algo na mão principal. */
    public boolean hasItem(Item item) {
        if (item == null) {
            return !this.getMainHandItem().isEmpty();
        }
        for (ItemStack stack : this.backpack.getItems()) {
            if (!stack.isEmpty() && stack.getItem() == item) {
                return true;
            }
        }
        for (EquipmentSlot slot : EQUIPMENT_SLOTS) {
            ItemStack stack = this.getItemBySlot(slot);
            if (!stack.isEmpty() && stack.getItem() == item) {
                return true;
            }
        }
        return false;
    }

    /** O que "give" sem item entrega: o último item coletado que ele ainda carrega; senão o da mão principal. */
    public Item defaultGiveItem() {
        if (this.lastCollected != null && this.hasItem(this.lastCollected)) {
            return this.lastCollected;
        }
        ItemStack main = this.getMainHandItem();
        return main.isEmpty() ? null : main.getItem();
    }

    /**
     * Retira até {@code count} itens (0 = a pilha inteira) do item pedido (null = o que está na mão).
     * Procura na mochila, depois nas mãos e na armadura; um slot do corpo que esvaziar é reequipado com
     * o melhor da mochila. Devolve a pilha retirada (vazia se não havia).
     */
    public ItemStack takeItem(Item item, int count) {
        if (item == null) {
            ItemStack hand = this.getMainHandItem();
            if (hand.isEmpty()) {
                return ItemStack.EMPTY;
            }
            item = hand.getItem();
        }
        for (int i = 0; i < this.backpack.getContainerSize(); i++) {
            ItemStack stack = this.backpack.getItem(i);
            if (!stack.isEmpty() && stack.getItem() == item) {
                int n = count <= 0 ? stack.getCount() : Math.min(count, stack.getCount());
                return this.backpack.removeItem(i, n);
            }
        }
        for (EquipmentSlot slot : EQUIPMENT_SLOTS) {
            ItemStack stack = this.getItemBySlot(slot);
            if (!stack.isEmpty() && stack.getItem() == item) {
                int n = count <= 0 ? stack.getCount() : Math.min(count, stack.getCount());
                ItemStack out = stack.split(n);
                if (stack.isEmpty()) {
                    this.setItemSlot(slot, ItemStack.EMPTY);
                    this.equipBest(slot);
                }
                return out;
            }
        }
        return ItemStack.EMPTY;
    }

    /** Conteúdo carregado (mãos, armadura, mochila), sem pilhas vazias. Cópias. */
    public List<ItemStack> carriedItems() {
        List<ItemStack> out = new ArrayList<>();
        for (EquipmentSlot slot : EQUIPMENT_SLOTS) {
            ItemStack stack = this.getItemBySlot(slot);
            if (!stack.isEmpty()) {
                out.add(stack.copy());
            }
        }
        for (ItemStack stack : this.backpack.getItems()) {
            if (!stack.isEmpty()) {
                out.add(stack.copy());
            }
        }
        return out;
    }

    /** ID do último item coletado/recebido ("" se nenhum). */
    public String lastCollectedId() {
        return this.lastCollected == null ? "" : BuiltInRegistries.ITEM.getKey(this.lastCollected).toString();
    }

    // ------------------------------------------------------------------ animação sincronizada

    @Override
    protected void defineSynchedData(SynchedEntityData.Builder builder) {
        super.defineSynchedData(builder);
        builder.define(DATA_ANIM_NAME, "");
        builder.define(DATA_ANIM_START, 0L);
        builder.define(DATA_ANIM_MODE, MODE_ONCE);
        builder.define(DATA_ANIM_DURATION, 0);
        builder.define(DATA_FACE, CompanionFace.NEUTRAL);
        builder.define(DATA_FACE_SINCE, 0L);
        builder.define(DATA_FACE_UNTIL, -1L);
        builder.define(DATA_ANTENNA, CompanionFace.ANTENNA_OFF);
        builder.define(DATA_POWER, POWER_ON);
        builder.define(DATA_POWER_SINCE, 0L);
        builder.define(DATA_SKIN, "");
    }

    /**
     * Inicia uma animação explícita (vazio = nenhuma). {@code durationTicks} 0 = duração natural
     * (ONCE) ou infinita (LOOP/HOLD). O início é o game time do nível, igual no cliente.
     */
    public void setAnimation(String name, int mode, int durationTicks) {
        SynchedEntityData data = this.getEntityData();
        data.set(DATA_ANIM_NAME, name == null ? "" : name);
        data.set(DATA_ANIM_START, this.level().getGameTime());
        data.set(DATA_ANIM_MODE, mode);
        data.set(DATA_ANIM_DURATION, Math.max(0, durationTicks));
    }

    public void clearAnimation() {
        if (!this.getAnimationName().isEmpty()) {
            this.setAnimation("", MODE_ONCE, 0);
        }
    }

    public String getAnimationName() {
        return this.getEntityData().get(DATA_ANIM_NAME);
    }

    @Override
    public String modbridgeAnimation() {
        return this.getAnimationName();
    }

    public long getAnimationStart() {
        return this.getEntityData().get(DATA_ANIM_START);
    }

    public int getAnimationMode() {
        return this.getEntityData().get(DATA_ANIM_MODE);
    }

    public int getAnimationDuration() {
        return this.getEntityData().get(DATA_ANIM_DURATION);
    }

    @Override
    public void onSyncedDataUpdated(List<SynchedEntityData.DataValue<?>> values) {
        super.onSyncedDataUpdated(values);
        if (!this.level().isClientSide()) {
            return;
        }
        String name = this.getAnimationName();
        long start = this.getAnimationStart();
        int mode = this.getAnimationMode();
        int duration = this.getAnimationDuration();
        if (!name.equals(this.clientAnimName) || start != this.clientAnimStart || mode != this.clientAnimMode
                || duration != this.clientAnimDuration) {
            this.prevAnimName = this.clientAnimName;
            this.prevAnimStart = this.clientAnimStart;
            this.prevAnimMode = this.clientAnimMode;
            this.prevAnimDuration = this.clientAnimDuration;
            this.animChangedAt = this.level().getGameTime();
            this.clientAnimName = name;
            this.clientAnimStart = start;
            this.clientAnimMode = mode;
            this.clientAnimDuration = duration;
        }
    }

    // Acesso para o renderer (cliente).
    public String getPrevAnimationName() {
        return this.prevAnimName;
    }

    public long getPrevAnimationStart() {
        return this.prevAnimStart;
    }

    public int getPrevAnimationMode() {
        return this.prevAnimMode;
    }

    public int getPrevAnimationDuration() {
        return this.prevAnimDuration;
    }

    public long getAnimationChangedAt() {
        return this.animChangedAt;
    }

    /** Nome genérico da animação atual (explícita, ou "walk"/"idle"; desligado: "shutdown"/"booting"), para o EntityState. */
    public String currentAnimationLabel() {
        int power = this.getPowerState();
        if (power == POWER_OFF) {
            return "shutdown";
        }
        if (power == POWER_BOOTING) {
            return "booting";
        }
        String name = this.getAnimationName();
        if (!name.isEmpty()) {
            return name;
        }
        boolean moving = this.getNavigation().isInProgress() || this.getDeltaMovement().horizontalDistanceSqr() > 1.0E-4;
        return moving ? "walk" : "idle";
    }

    // ------------------------------------------------------------------ aparência e vida (protocolo 1.6)

    /** Expressões da viseira (só no servidor). */
    CompanionFace face() {
        if (this.face == null) {
            this.face = new CompanionFace(this);
        }
        return this.face;
    }

    /** Desligar/religar e cura com minérios (só no servidor). */
    CompanionVitals vitals() {
        if (this.vitals == null) {
            this.vitals = new CompanionVitals(this);
        }
        return this.vitals;
    }

    /**
     * Desligado (vida chegou a 0) ou inicializando (religando): não executa ações (control_companion →
     * {@code UNAVAILABLE "desligado"}), é invulnerável e os monstros o ignoram. Vale nos dois lados
     * (dado sincronizado). O {@link CompanionController} consulta isto para encerrar a ação em andamento
     * com {@code reason = "shutdown"}.
     */
    public boolean isPoweredOff() {
        return this.getPowerState() != POWER_ON;
    }

    /** {@link #POWER_ON}, {@link #POWER_OFF} ou {@link #POWER_BOOTING}. */
    public int getPowerState() {
        return this.getEntityData().get(DATA_POWER);
    }

    /** Game time da última mudança de energia (desligou, começou a religar, religou). */
    public long getPowerSince() {
        return this.getEntityData().get(DATA_POWER_SINCE);
    }

    void setPowerState(int state, long since) {
        this.getEntityData().set(DATA_POWER, state);
        this.getEntityData().set(DATA_POWER_SINCE, since);
        this.face().refresh();
    }

    /** "on" | "off" | "booting" (EntityState.extra.power_state). */
    public String powerStateName() {
        return switch (this.getPowerState()) {
            case POWER_OFF -> "off";
            case POWER_BOOTING -> "booting";
            default -> "on";
        };
    }

    /** Expressão efetiva na viseira (de {@link CompanionFace#FACES}, ou "off"/"booting"). */
    public String getFaceName() {
        return this.getEntityData().get(DATA_FACE);
    }

    /** Game time em que a expressão atual começou (o cliente anima os quadros a partir daqui). */
    public long getFaceSince() {
        return this.getEntityData().get(DATA_FACE_SINCE);
    }

    /** Game time em que a expressão temporária atual acaba (-1 = sem prazo / automática). */
    public long getFaceUntil() {
        return this.getEntityData().get(DATA_FACE_UNTIL);
    }

    /** {@link CompanionFace#ANTENNA_OFF}, {@link CompanionFace#ANTENNA_ON} ou {@link CompanionFace#ANTENNA_BLINK}. */
    public int getAntennaMode() {
        return this.getEntityData().get(DATA_ANTENNA);
    }

    /** Cor do corpo: "" = padrão (azul, companion.png), senão um de {@link CompanionSkins#SKINS}. Vale nos dois lados. */
    public String getSkin() {
        return this.getEntityData().get(DATA_SKIN);
    }

    /**
     * Troca a cor do corpo ({@code CompanionExpression.skin}): {@link CompanionSkins#DEFAULT}, vazio ou nome
     * desconhecido = padrão. Sincronizada (todos veem igual) e salva no mundo; vale também desligado.
     */
    public void setSkin(String skin) {
        this.getEntityData().set(DATA_SKIN, CompanionSkins.normalize(skin));
    }

    void setFaceData(String face, long since, long until) {
        SynchedEntityData data = this.getEntityData();
        data.set(DATA_FACE, face);
        data.set(DATA_FACE_SINCE, since);
        data.set(DATA_FACE_UNTIL, until);
    }

    /**
     * Protocolo 1.6 ({@code expression}): {@code face} vazio = não muda, "auto" = volta ao automático, senão
     * força a expressão por {@code durationMs} (0 = até "auto"/outra); {@code antenna} vazio = não muda,
     * "on" | "off" | "blink". Os valores já devem ter sido validados ({@link CompanionFace}).
     */
    public void express(String face, long durationMs, String antenna) {
        if (antenna != null && !antenna.isEmpty()) {
            int mode = CompanionFace.antennaMode(antenna);
            if (mode >= 0) {
                this.getEntityData().set(DATA_ANTENNA, mode);
            }
        }
        if (face != null && !face.isEmpty()) {
            this.face().force(face.trim().toLowerCase(Locale.ROOT), durationMs);
        }
        this.face().refresh();
    }

    /** Expressão forçada pelo script em vigor ("" = automático). Só no servidor. */
    public String forcedFace() {
        return this.face().forcedFace();
    }

    /** Alguém passou um item a ele (CompanionEvents.itemReceived): surprised; minério → love. */
    void onGiftReceived(String itemId) {
        if (!this.level().isClientSide() && !this.isPoweredOff()) {
            this.face().onGift(CompanionVitals.isCureId(itemId));
        }
    }

    @Override
    public String modbridgePose() {
        return this.isPoweredOff() ? "shutdown" : "";
    }

    @Override
    public Map<String, Value> modbridgeExtras() {
        Map<String, Value> extra = new LinkedHashMap<>();
        extra.put("powered", ProtoValues.bool(!this.isPoweredOff()));
        extra.put("power_state", ProtoValues.str(this.powerStateName()));
        extra.put("expression", ProtoValues.str(this.getFaceName()));
        extra.put("antenna", ProtoValues.str(CompanionFace.antennaName(this.getAntennaMode())));
        extra.put("skin", ProtoValues.str(this.getSkin()));
        if (!this.level().isClientSide()) {
            String forced = this.forcedFace();
            extra.put("expression_mode", ProtoValues.str(forced.isEmpty() ? CompanionFace.AUTO : "forced"));
        }
        return extra;
    }
}
