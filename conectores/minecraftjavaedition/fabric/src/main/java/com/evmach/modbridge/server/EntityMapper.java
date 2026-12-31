package com.evmach.modbridge.server;

import java.util.ArrayList;
import java.util.Comparator;
import java.util.List;
import java.util.Locale;
import java.util.UUID;

import com.evmach.modbridge.core.ModBridgeCore;
import com.evmach.modbridge.core.Values;
import com.evmach.modbridge.mixin.MobAccessor;
import com.evmach.modbridge.protocol.v1.AiGoal;
import com.evmach.modbridge.protocol.v1.EntityRef;
import com.evmach.modbridge.protocol.v1.EntityState;
import com.evmach.modbridge.protocol.v1.Rotation;

import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.resources.Identifier;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.EntityType;
import net.minecraft.world.entity.LivingEntity;
import net.minecraft.world.entity.Mob;
import net.minecraft.world.entity.NeutralMob;
import net.minecraft.world.entity.Pose;
import net.minecraft.world.entity.TamableAnimal;
import net.minecraft.world.entity.ai.goal.GoalSelector;
import net.minecraft.world.entity.ai.goal.WrappedGoal;
import net.minecraft.world.entity.monster.Creeper;
import net.minecraft.world.entity.monster.Enderman;
import net.minecraft.world.entity.monster.Enemy;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.item.ItemStack;

/** Converte entidades do Minecraft para o protocolo (EntityRef, EntityState, AiGoal, Vec3). */
public final class EntityMapper {
    public static final String GAME = ModBridgeCore.GAME;
    public static final String COMPANION_TYPE = "modbridge:companion";
    private static final Identifier COMPANION_ID = Identifier.fromNamespaceAndPath("modbridge", "companion");
    private static volatile EntityType<?> companionType;

    private EntityMapper() {
    }

    // ---------------------------------------------------------------- contrato (CONTRACTS.md §10.2)

    /**
     * Animação atual: a genérica de {@link Animations} ou, se não houver, a da própria entidade
     * ({@link AnimatedEntity}, ex.: o companheiro).
     */
    public static String animationOf(Entity entity) {
        String current = Animations.current(entity);
        if (current.isEmpty() && entity instanceof AnimatedEntity animated) {
            String own = animated.modbridgeAnimation();
            return own == null ? "" : own;
        }
        return current;
    }

    public static EntityRef ref(Entity entity) {
        return ref(entity.getStringUUID());
    }

    public static EntityState state(Entity entity, boolean includeGoals) {
        EntityState.Builder b = EntityState.newBuilder()
                .setRef(ref(entity))
                .setType(typeId(entity))
                .setName(entity.getName().getString())
                .setPosition(fromVec3(entity.position()))
                .setRotation(Rotation.newBuilder().setYaw(entity.getYRot()).setPitch(entity.getXRot()))
                .setVelocity(fromVec3(entity.getDeltaMovement().scale(20.0)))
                .setAlive(entity.isAlive())
                .setPose(pose(entity))
                .setAnimation(animationOf(entity))
                .setWorld(Worlds.id(entity.level()));
        b.addAllTags(tags(entity));

        b.putExtra("head_yaw", Values.of((double) entity.getYHeadRot()));
        b.putExtra("on_ground", Values.of(entity.onGround()));
        b.putExtra("in_water", Values.of(entity.isInWater()));
        // Fôlego (protocolo 1.7): afogamento é a morte mais boba de um piloto automático — quem decide precisa ver.
        b.putExtra("underwater", Values.of(entity.isUnderWater()));
        b.putExtra("air", Values.of(entity.getAirSupply()));
        b.putExtra("max_air", Values.of(entity.getMaxAirSupply()));
        b.putExtra("numeric_id", Values.of(entity.getId()));
        if (entity.hasCustomName()) {
            b.putExtra("custom_name", Values.of(entity.getCustomName().getString()));
        }
        if (entity.isPassenger() && entity.getVehicle() != null) {
            b.putExtra("vehicle", Values.of(entity.getVehicle().getStringUUID()));
        }

        if (entity instanceof LivingEntity living) {
            b.setHealth(living.getHealth());
            b.setMaxHealth(living.getMaxHealth());
            b.putExtra("armor", Values.of(living.getArmorValue()));
            ItemStack main = living.getMainHandItem();
            if (!main.isEmpty()) {
                b.putExtra("held_item", Values.of(itemId(main)));
            }
            ItemStack off = living.getOffhandItem();
            if (!off.isEmpty()) {
                b.putExtra("offhand_item", Values.of(itemId(off)));
            }
            b.putExtra("baby", Values.of(living.isBaby()));
            b.putExtra("using_item", Values.of(living.isUsingItem()));
        }
        if (entity instanceof Player player) {
            b.putExtra("sneaking", Values.of(player.isShiftKeyDown()));
            b.putExtra("sprinting", Values.of(player.isSprinting()));
            b.putExtra("flying", Values.of(player.getAbilities().flying));
            b.putExtra("creative", Values.of(player.isCreative()));
            b.putExtra("spectator", Values.of(player.isSpectator()));
        }
        if (entity instanceof Mob mob) {
            LivingEntity target = mob.getTarget();
            if (target != null) {
                b.setTarget(ref(target));
            }
            b.putExtra("aggressive", Values.of(mob.isAggressive()));
            b.putExtra("no_ai", Values.of(mob.isNoAi()));
            // Reflexos (pacote de aprendizado do Minecraft): creeper chiando e provocável irritado.
            if (mob instanceof Creeper creeper) {
                b.putExtra("swelling", Values.of(creeper.getSwellDir() > 0 || creeper.isIgnited()));
            }
            b.putExtra("angry", Values.of(isAngry(mob, target)));
            if (includeGoals) {
                b.addAllGoals(goals(mob));
            }
        }
        if (entity instanceof AnimatedEntity animated) {
            // Protocolo 1.6: extras da própria entidade (o companheiro: powered, expression, antenna...).
            b.putAllExtra(animated.modbridgeExtras());
        }
        if (isCompanion(entity)) {
            // Reflexos: água/lava/queda perto do companheiro (varredura pequena; só para ele).
            Surroundings.put(b, entity);
        }
        return b.build();
    }

    /**
     * "Irritado" (extra {@code angry}): o neutro está bravo ({@link NeutralMob#isAngry()}: enderman, lobo, abelha,
     * golem de ferro, urso polar, piglin-zumbi...), o enderman está "assustador" ({@link Enderman#isCreepy()}: olharam
     * para ele) ou, para qualquer outro mob, ele tem um alvo agora.
     */
    static boolean isAngry(Mob mob, LivingEntity target) {
        if (mob instanceof Enderman enderman && enderman.isCreepy()) {
            return true;
        }
        if (mob instanceof NeutralMob neutral) {
            return neutral.isAngry() || target != null;
        }
        return target != null;
    }

    /** Procura por UUID (string) em todos os níveis do servidor. Aceita também o nome de um jogador. */
    public static Entity find(MinecraftServer server, String id) {
        if (server == null || id == null || id.isEmpty()) {
            return null;
        }
        UUID uuid = parseUuid(id);
        if (uuid != null) {
            for (ServerLevel level : server.getAllLevels()) {
                Entity e = level.getEntity(uuid);
                if (e != null) {
                    return e;
                }
            }
            return null;
        }
        return server.getPlayerList().getPlayer(id);
    }

    public static net.minecraft.world.phys.Vec3 toVec3(com.evmach.modbridge.protocol.v1.Vec3 v) {
        return new net.minecraft.world.phys.Vec3(v.getX(), v.getY(), v.getZ());
    }

    public static com.evmach.modbridge.protocol.v1.Vec3 fromVec3(net.minecraft.world.phys.Vec3 v) {
        return com.evmach.modbridge.protocol.v1.Vec3.newBuilder().setX(v.x).setY(v.y).setZ(v.z).build();
    }

    // ---------------------------------------------------------------- utilitários do núcleo

    /** Referência só pelo id (para entidades que já sumiram). */
    public static EntityRef ref(String id) {
        return EntityRef.newBuilder().setGame(GAME).setSession(ServerRuntime.sessionId()).setId(id).build();
    }

    public static UUID parseUuid(String id) {
        try {
            return UUID.fromString(id.trim());
        } catch (IllegalArgumentException e) {
            return null;
        }
    }

    /** Id de registro do tipo, ex.: "minecraft:zombie". */
    public static String typeId(Entity entity) {
        return EntityType.getKey(entity.getType()).toString();
    }

    public static String itemId(ItemStack stack) {
        return BuiltInRegistries.ITEM.getKey(stack.getItem()).toString();
    }

    /** true se a entidade é do tipo {@code modbridge:companion} (registrado pela parte features). */
    public static boolean isCompanion(Entity entity) {
        EntityType<?> type = companionType;
        if (type == null) {
            if (!BuiltInRegistries.ENTITY_TYPE.containsKey(COMPANION_ID)) {
                return false;
            }
            type = BuiltInRegistries.ENTITY_TYPE.getValue(COMPANION_ID);
            companionType = type;
        }
        return entity.getType() == type;
    }

    /** true se a entidade é um NPC (Mob que não é jogador nem companheiro). */
    public static boolean isNpc(Entity entity) {
        return entity instanceof Mob && !(entity instanceof Player) && !isCompanion(entity);
    }

    /** Marcadores genéricos: player, local, npc, companion, hostile, passive. */
    public static List<String> tags(Entity entity) {
        List<String> tags = new ArrayList<>(3);
        if (entity instanceof Player) {
            tags.add("player");
            if (entity instanceof ServerPlayer sp && isLocalPlayer(sp)) {
                tags.add("local");
            }
            return tags;
        }
        if (isCompanion(entity)) {
            tags.add("companion");
            return tags;
        }
        if (entity instanceof Mob) {
            tags.add("npc");
            if (entity instanceof Enemy) {
                tags.add("hostile");
            } else {
                tags.add("passive");
            }
        } else if (entity instanceof Enemy) {
            tags.add("hostile");
        }
        return tags;
    }

    /** O dono do mundo num servidor integrado (singleplayer/LAN). */
    public static boolean isLocalPlayer(ServerPlayer player) {
        MinecraftServer server = player.level().getServer();
        return server != null && !server.isDedicatedServer() && server.isSingleplayerOwner(player.nameAndId());
    }

    /** Pose genérica: standing, crouching, swimming, sleeping, flying, dying, sitting... */
    public static String pose(Entity entity) {
        if (entity instanceof AnimatedEntity animated) {
            // Protocolo 1.6: pose própria (ex.: "shutdown" do companheiro desligado).
            String own = animated.modbridgePose();
            if (own != null && !own.isEmpty()) {
                return own;
            }
        }
        if (entity instanceof Player player && player.getAbilities().flying) {
            return "flying";
        }
        if (entity instanceof TamableAnimal tamable && tamable.isInSittingPose()) {
            return "sitting";
        }
        if (entity instanceof LivingEntity living && living.isDeadOrDying()) {
            return "dying";
        }
        Pose pose = entity.getPose();
        if (pose == Pose.STANDING) {
            return "standing";
        }
        if (pose == Pose.CROUCHING) {
            return "crouching";
        }
        if (pose == Pose.SWIMMING) {
            return "swimming";
        }
        if (pose == Pose.SLEEPING) {
            return "sleeping";
        }
        if (pose == Pose.FALL_FLYING) {
            return "flying";
        }
        if (pose == Pose.DYING) {
            return "dying";
        }
        if (pose == Pose.SITTING) {
            return "sitting";
        }
        if (pose == Pose.SPIN_ATTACK) {
            return "spin_attack";
        }
        if (pose == Pose.LONG_JUMPING) {
            return "jumping";
        }
        return pose.name().toLowerCase(Locale.ROOT);
    }

    /** Goals de IA (goalSelector + targetSelector), ordenados por prioridade. */
    public static List<AiGoal> goals(Mob mob) {
        List<AiGoal> out = new ArrayList<>();
        MobAccessor accessor = (MobAccessor) mob;
        addGoals(out, accessor.modbridge$getGoalSelector(), "goal");
        addGoals(out, accessor.modbridge$getTargetSelector(), "target");
        out.sort(Comparator.comparingInt(AiGoal::getPriority));
        return out;
    }

    /** Assinatura barata dos goals (nomes, prioridades, rodando), para detectar mudança sem alocar. */
    public static long goalsSignature(Mob mob) {
        MobAccessor accessor = (MobAccessor) mob;
        long h = signature(accessor.modbridge$getGoalSelector(), 17L);
        return signature(accessor.modbridge$getTargetSelector(), h * 31L + 7L);
    }

    public static String goalName(WrappedGoal wrapped) {
        Class<?> c = wrapped.getGoal().getClass();
        String name = c.getSimpleName();
        if (name.isEmpty()) {
            String full = c.getName();
            name = full.substring(full.lastIndexOf('.') + 1);
        }
        return name;
    }

    private static void addGoals(List<AiGoal> out, GoalSelector selector, String kind) {
        if (selector == null) {
            return;
        }
        for (WrappedGoal wrapped : selector.getAvailableGoals()) {
            out.add(AiGoal.newBuilder()
                    .setName(goalName(wrapped))
                    .setPriority(wrapped.getPriority())
                    .setRunning(wrapped.isRunning())
                    .putExtra("selector", Values.of(kind))
                    .build());
        }
    }

    private static long signature(GoalSelector selector, long seed) {
        long h = seed;
        if (selector == null) {
            return h;
        }
        for (WrappedGoal wrapped : selector.getAvailableGoals()) {
            h = h * 31L + System.identityHashCode(wrapped.getGoal().getClass());
            h = h * 31L + wrapped.getPriority();
            h = h * 31L + (wrapped.isRunning() ? 1L : 0L);
        }
        return h;
    }
}
