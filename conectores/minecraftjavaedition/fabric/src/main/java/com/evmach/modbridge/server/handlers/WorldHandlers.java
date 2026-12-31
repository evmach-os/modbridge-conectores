package com.evmach.modbridge.server.handlers;

import java.util.Locale;
import java.util.Map;
import java.util.Optional;

import com.evmach.modbridge.core.Values;
import com.evmach.modbridge.protocol.v1.Command;
import com.evmach.modbridge.protocol.v1.CommandResult;
import com.evmach.modbridge.protocol.v1.DespawnRequest;
import com.evmach.modbridge.protocol.v1.GetBlocksRequest;
import com.evmach.modbridge.protocol.v1.GetObjectsRequest;
import com.evmach.modbridge.protocol.v1.GetWorldRequest;
import com.evmach.modbridge.protocol.v1.SetBlockRequest;
import com.evmach.modbridge.protocol.v1.SetTimeRequest;
import com.evmach.modbridge.protocol.v1.SetWeatherRequest;
import com.evmach.modbridge.protocol.v1.SpawnEntityRequest;
import com.evmach.modbridge.protocol.v1.Value;
import com.evmach.modbridge.server.Animations;
import com.evmach.modbridge.server.BlockReader;
import com.evmach.modbridge.server.CommandContext;
import com.evmach.modbridge.server.EntityMapper;
import com.evmach.modbridge.server.NpcOrders;
import com.evmach.modbridge.server.Results;
import com.evmach.modbridge.server.ServerCommandRouter;
import com.evmach.modbridge.server.WorldObjects;
import com.evmach.modbridge.server.Worlds;

import net.minecraft.core.BlockPos;
import net.minecraft.core.Holder;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.network.chat.Component;
import net.minecraft.resources.Identifier;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.util.Mth;
import net.minecraft.world.clock.ServerClockManager;
import net.minecraft.world.clock.WorldClock;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.EntitySpawnReason;
import net.minecraft.world.entity.EntityType;
import net.minecraft.world.entity.LivingEntity;
import net.minecraft.world.entity.Mob;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.properties.Property;

/**
 * get_world, set_time, set_weather, set_block, get_blocks (protocolo 1.8), get_objects (complemento do 1.9),
 * spawn_entity, despawn (lado servidor).
 */
public final class WorldHandlers {
    private WorldHandlers() {
    }

    public static void register() {
        ServerCommandRouter.registerDefault(Command.OpCase.GET_WORLD, WorldHandlers::getWorld);
        ServerCommandRouter.registerDefault(Command.OpCase.SET_TIME, WorldHandlers::setTime);
        ServerCommandRouter.registerDefault(Command.OpCase.SET_WEATHER, WorldHandlers::setWeather);
        ServerCommandRouter.registerDefault(Command.OpCase.SET_BLOCK, WorldHandlers::setBlock);
        ServerCommandRouter.registerDefault(Command.OpCase.GET_BLOCKS, WorldHandlers::getBlocks);
        ServerCommandRouter.registerDefault(Command.OpCase.GET_OBJECTS, WorldHandlers::getObjects);
        ServerCommandRouter.registerDefault(Command.OpCase.SPAWN_ENTITY, WorldHandlers::spawnEntity);
        ServerCommandRouter.registerDefault(Command.OpCase.DESPAWN, WorldHandlers::despawn);
    }

    static CommandResult getWorld(MinecraftServer server, Command command) {
        GetWorldRequest req = command.getGetWorld();
        ServerLevel level = Worlds.level(server, req.getWorld());
        if (level == null) {
            return Results.notFound("mundo desconhecido: " + req.getWorld());
        }
        return Results.okWorld(Worlds.state(server, level));
    }

    /**
     * Protocolo 1.8: lê os blocos de uma região ({@link BlockReader}). Mundo vazio = o do jogador que pediu (relé) ou
     * o do jogador principal; sem jogador, o overworld.
     */
    static CommandResult getBlocks(MinecraftServer server, Command command) {
        GetBlocksRequest req = command.getGetBlocks();
        if (!req.hasMin() || !req.hasMax()) {
            return Results.invalid("get_blocks exige min e max");
        }
        ServerLevel level;
        if (req.getWorld().isBlank()) {
            ServerPlayer player = CommandContext.actor() != null ? CommandContext.actor() : PlayerHandlers.mainPlayer(server);
            level = player != null ? player.level() : server.overworld();
        } else {
            level = Worlds.level(server, req.getWorld());
        }
        if (level == null) {
            return Results.notFound("mundo desconhecido: " + req.getWorld());
        }
        try {
            return Results.okBlocks(BlockReader.read(level, Worlds.id(level), req.getMin(), req.getMax(), req.getIncludeInfo()));
        } catch (BlockReader.InvalidRegion e) {
            return Results.invalid(e.getMessage());
        }
    }

    /**
     * Complemento do 1.9: objetos por perto ({@link WorldObjects}). Mundo vazio = o do jogador que pediu (relé) ou o do
     * jogador principal; {@code center} vazio = a posição desse jogador (precisa estar no mundo pedido).
     */
    static CommandResult getObjects(MinecraftServer server, Command command) {
        GetObjectsRequest req = command.getGetObjects();
        ServerPlayer player = CommandContext.actor() != null ? CommandContext.actor() : PlayerHandlers.mainPlayer(server);
        ServerLevel level;
        if (req.getWorld().isBlank()) {
            level = player != null ? player.level() : server.overworld();
        } else {
            level = Worlds.level(server, req.getWorld());
        }
        if (level == null) {
            return Results.notFound("mundo desconhecido: " + req.getWorld());
        }
        double radius = req.getRadiusM();
        if (!Double.isFinite(radius) || radius < 0.0 || radius > WorldObjects.MAX_RADIUS) {
            return Results.invalid("get_objects.radius_m vale de 0 (padrão " + WorldObjects.DEFAULT_RADIUS + ") a "
                    + WorldObjects.MAX_RADIUS);
        }
        if (req.getLimit() < 0 || req.getLimit() > WorldObjects.MAX_LIMIT) {
            return Results.invalid("get_objects.limit vale de 0 (padrão " + WorldObjects.DEFAULT_LIMIT + ") a "
                    + WorldObjects.MAX_LIMIT);
        }
        net.minecraft.world.phys.Vec3 center;
        if (req.hasCenter()) {
            center = EntityMapper.toVec3(req.getCenter());
            if (!Double.isFinite(center.x) || !Double.isFinite(center.y) || !Double.isFinite(center.z)) {
                return Results.invalid("get_objects.center com valores não finitos");
            }
        } else if (player != null && player.level() == level) {
            center = player.position();
        } else {
            return Results.invalid("get_objects sem center e sem jogador nesse mundo");
        }
        double r = radius > 0.0 ? radius : WorldObjects.DEFAULT_RADIUS;
        int limit = req.getLimit() > 0 ? req.getLimit() : WorldObjects.DEFAULT_LIMIT;
        return Results.okObjects(WorldObjects.scan(level, Worlds.id(level), center, r,
                WorldObjects.kinds(req.getKindsList()), limit));
    }

    /** Hora do dia em ms (0..1 200 000) -> ticks (/50), mantendo o número do dia atual. */
    static CommandResult setTime(MinecraftServer server, Command command) {
        SetTimeRequest req = command.getSetTime();
        ServerLevel level = Worlds.level(server, req.getWorld());
        if (level == null) {
            return Results.notFound("mundo desconhecido: " + req.getWorld());
        }
        Optional<Holder<WorldClock>> clock = Worlds.clock(level);
        if (clock.isEmpty()) {
            return Results.unsupported("o mundo " + Worlds.id(level) + " não tem relógio");
        }
        long targetOfDay = Math.floorMod(req.getTimeOfDayMs() / Worlds.MS_PER_TICK, Worlds.DAY_TICKS);
        ServerClockManager clocks = server.clockManager();
        long current = clocks.getInstance(clock.get()).totalTicks();
        long total = current - Math.floorMod(current, Worlds.DAY_TICKS) + targetOfDay;
        clocks.setTotalTicks(clock.get(), total);
        return Results.ok(Results.reply()
                .putData("time_of_day_ms", Values.of(targetOfDay * Worlds.MS_PER_TICK))
                .putData("clock_ticks", Values.of(total))
                .build());
    }

    /** "clear" | "rain" | "thunder"; duration_ms <= 0 usa a duração aleatória padrão do jogo. */
    static CommandResult setWeather(MinecraftServer server, Command command) {
        SetWeatherRequest req = command.getSetWeather();
        String weather = req.getWeather().trim().toLowerCase(Locale.ROOT);
        ServerLevel level = Worlds.level(server, req.getWorld());
        if (level == null) {
            return Results.notFound("mundo desconhecido: " + req.getWorld());
        }
        long ticks = req.getDurationMs() > 0L ? Math.max(1L, req.getDurationMs() / Worlds.MS_PER_TICK) : -1L;
        int duration = ticks > Integer.MAX_VALUE ? Integer.MAX_VALUE : (int) ticks;
        switch (weather) {
            case "clear", "sun", "sunny":
                server.setWeatherParameters(duration > 0 ? duration : ServerLevel.RAIN_DELAY.sample(level.getRandom()),
                        0, false, false);
                break;
            case "rain", "raining":
                server.setWeatherParameters(0, duration > 0 ? duration : ServerLevel.RAIN_DURATION.sample(level.getRandom()),
                        true, false);
                break;
            case "thunder", "storm", "thunderstorm":
                server.setWeatherParameters(0,
                        duration > 0 ? duration : ServerLevel.THUNDER_DURATION.sample(level.getRandom()), true, true);
                break;
            default:
                return Results.invalid("clima inválido: '" + req.getWeather() + "' (use clear, rain ou thunder)");
        }
        return Results.ok(Results.reply()
                .putData("weather", Values.of(weather.startsWith("thunder") || weather.equals("storm") ? "thunder"
                        : weather.startsWith("rain") ? "rain" : "clear"))
                .putData("global", Values.of(true))
                .build());
    }

    static CommandResult setBlock(MinecraftServer server, Command command) {
        SetBlockRequest req = command.getSetBlock();
        if (!req.hasPosition()) {
            return Results.invalid("set_block exige position");
        }
        ServerLevel level = Worlds.level(server, req.getWorld());
        if (level == null) {
            return Results.notFound("mundo desconhecido: " + req.getWorld());
        }
        Identifier id = Identifier.tryParse(req.getBlock().trim());
        if (id == null) {
            return Results.invalid("id de bloco inválido: '" + req.getBlock() + "'");
        }
        if (!BuiltInRegistries.BLOCK.containsKey(id)) {
            return Results.notFound("bloco desconhecido: " + id);
        }
        Block block = BuiltInRegistries.BLOCK.getValue(id);
        BlockState state = block.defaultBlockState();
        for (Map.Entry<String, Value> entry : req.getExtraMap().entrySet()) {
            Property<?> property = block.getStateDefinition().getProperty(entry.getKey());
            if (property == null) {
                return Results.invalid("o bloco " + id + " não tem a propriedade '" + entry.getKey() + "'");
            }
            String raw = Values.asString(entry.getValue());
            BlockState next = withProperty(state, property, raw);
            if (next == null) {
                return Results.invalid("valor inválido para " + entry.getKey() + ": '" + raw + "'");
            }
            state = next;
        }
        BlockPos pos = BlockPos.containing(req.getPosition().getX(), req.getPosition().getY(), req.getPosition().getZ());
        if (!level.isInWorldBounds(pos)) {
            return Results.invalid("posição fora dos limites do mundo: " + pos.toShortString());
        }
        boolean changed = level.setBlock(pos, state, Block.UPDATE_ALL);
        return Results.ok(Results.reply()
                .putData("changed", Values.of(changed))
                .putData("state", Values.of(state.toString()))
                .build());
    }

    static CommandResult spawnEntity(MinecraftServer server, Command command) {
        SpawnEntityRequest req = command.getSpawnEntity();
        Identifier id = Identifier.tryParse(req.getType().trim());
        if (id == null) {
            return Results.invalid("tipo de entidade inválido: '" + req.getType() + "'");
        }
        if (!BuiltInRegistries.ENTITY_TYPE.containsKey(id)) {
            return Results.notFound("tipo de entidade desconhecido: " + id);
        }
        EntityType<?> type = BuiltInRegistries.ENTITY_TYPE.getValue(id);
        ServerLevel level = Worlds.level(server, req.getWorld());
        if (level == null) {
            return Results.notFound("mundo desconhecido: " + req.getWorld());
        }
        double x;
        double y;
        double z;
        if (req.hasPosition()) {
            x = req.getPosition().getX();
            y = req.getPosition().getY();
            z = req.getPosition().getZ();
        } else {
            com.evmach.modbridge.protocol.v1.Vec3 spawn = Worlds.spawn(level);
            x = spawn.getX();
            y = spawn.getY();
            z = spawn.getZ();
        }
        BlockPos blockPos = BlockPos.containing(x, y, z);
        if (!Level.isInSpawnableBounds(blockPos)) {
            return Results.invalid("posição fora dos limites do mundo");
        }
        Entity entity = type.create(level, EntitySpawnReason.COMMAND);
        if (entity == null) {
            return Results.failure("o jogo não criou a entidade " + id + " (tipo não invocável?)");
        }
        float yaw = req.hasRotation() ? Mth.wrapDegrees(req.getRotation().getYaw()) : entity.getYRot();
        float pitch = req.hasRotation() ? Math.max(-90.0F, Math.min(90.0F, req.getRotation().getPitch())) : entity.getXRot();
        entity.snapTo(x, y, z, yaw, pitch);
        if (entity instanceof LivingEntity living) {
            living.setYHeadRot(yaw);
            living.setYBodyRot(yaw);
        }
        Map<String, Value> extra = req.getExtraMap();
        if (entity instanceof Mob mob) {
            if (Values.asBool(extra.get("finalize"), true)) {
                mob.finalizeSpawn(level, level.getCurrentDifficultyAt(blockPos), EntitySpawnReason.COMMAND, null);
                // finalizeSpawn pode girar o mob; reaplica a rotação pedida.
                if (req.hasRotation()) {
                    mob.snapTo(x, y, z, yaw, pitch);
                    mob.setYHeadRot(yaw);
                    mob.setYBodyRot(yaw);
                }
            }
            if (Values.asBool(extra.get("persistent"), false)) {
                mob.setPersistenceRequired();
            }
            if (Values.asBool(extra.get("no_ai"), false)) {
                mob.setNoAi(true);
            }
        }
        if (!req.getName().isEmpty()) {
            entity.setCustomName(Component.literal(req.getName()));
            entity.setCustomNameVisible(Values.asBool(extra.get("name_visible"), true));
        }
        if (!level.tryAddFreshEntityWithPassengers(entity)) {
            return Results.failure("não foi possível adicionar a entidade ao mundo (UUID duplicado?)");
        }
        return Results.ok(EntityMapper.state(entity, entity instanceof Mob));
    }

    static CommandResult despawn(MinecraftServer server, Command command) {
        DespawnRequest req = command.getDespawn();
        Entity entity = EntityMapper.find(server, req.getEntityId());
        if (entity == null) {
            return Results.notFound("entidade não encontrada: " + req.getEntityId());
        }
        if (entity instanceof Player) {
            return Results.invalid("jogadores não podem ser removidos com despawn");
        }
        NpcOrders.clearMovement(entity);
        Animations.stop(entity);
        entity.discard();
        return Results.ok(Results.reply().putData("id", Values.of(entity.getStringUUID())).build());
    }

    /** Aplica uma propriedade de bloco a partir do texto; null se o valor não existe. */
    private static <T extends Comparable<T>> BlockState withProperty(BlockState state, Property<T> property, String raw) {
        Optional<T> value = property.getValue(raw);
        if (value.isEmpty()) {
            return null;
        }
        return state.setValue(property, value.get());
    }
}
