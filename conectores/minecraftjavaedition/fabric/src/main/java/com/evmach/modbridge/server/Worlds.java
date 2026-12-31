package com.evmach.modbridge.server;

import java.nio.file.Path;
import java.text.Normalizer;
import java.util.Optional;

import com.evmach.modbridge.core.Values;
import com.evmach.modbridge.protocol.v1.WorldState;

import net.minecraft.core.BlockPos;
import net.minecraft.core.Holder;
import net.minecraft.core.registries.Registries;
import net.minecraft.resources.Identifier;
import net.minecraft.resources.ResourceKey;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.clock.WorldClock;
import net.minecraft.world.clock.WorldClocks;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.saveddata.WeatherData;
import net.minecraft.world.level.storage.LevelResource;

/**
 * Mundo/dimensões e relógio. No Minecraft 26.x a hora do dia vem de um relógio ({@code WorldClock})
 * gerenciado pelo {@code ServerClockManager}; o clima é global do servidor.
 */
public final class Worlds {
    /** Ticks por dia de jogo (SharedConstants.TICKS_PER_GAME_DAY). */
    public static final long DAY_TICKS = 24000L;
    public static final long MS_PER_TICK = 50L;
    public static final long DAY_LENGTH_MS = DAY_TICKS * MS_PER_TICK;
    /** Máximo de caracteres da parte "pasta" do {@code save_id} (a semente vem depois). */
    private static final int SAVE_FOLDER_MAX = 64;

    private Worlds() {
    }

    /** Nível pelo id ("minecraft:the_nether" ou "the_nether"); vazio = overworld; null se não existe. */
    public static ServerLevel level(MinecraftServer server, String world) {
        if (world == null || world.isEmpty()) {
            return server.overworld();
        }
        Identifier id = Identifier.tryParse(world.trim());
        if (id == null) {
            return null;
        }
        return server.getLevel(ResourceKey.create(Registries.DIMENSION, id));
    }

    public static String id(Level level) {
        return level.dimension().identifier().toString();
    }

    /** Relógio que define a hora do dia do nível (o padrão da dimensão, senão o do overworld). */
    public static Optional<Holder<WorldClock>> clock(ServerLevel level) {
        Optional<Holder<WorldClock>> own = level.dimensionType().defaultClock();
        if (own.isPresent()) {
            return own;
        }
        return level.registryAccess().get(WorldClocks.OVERWORLD).map(ref -> (Holder<WorldClock>) ref);
    }

    /** Total de ticks do relógio do nível (0 se não houver relógio). */
    public static long clockTicks(ServerLevel level) {
        Optional<Holder<WorldClock>> clock = clock(level);
        if (clock.isEmpty()) {
            return 0L;
        }
        return level.getServer().clockManager().getInstance(clock.get()).totalTicks();
    }

    public static long timeOfDayTicks(ServerLevel level) {
        return Math.floorMod(clockTicks(level), DAY_TICKS);
    }

    /**
     * Clima atual. No servidor usa o estado autoritativo ({@code WeatherData}, global no 26.x);
     * {@code Level#isRaining()} reflete só o nível visual de chuva, que sobe aos poucos a cada tick.
     */
    public static String weather(Level level) {
        if (level instanceof ServerLevel serverLevel) {
            WeatherData data = serverLevel.getServer().getWeatherData();
            if (data.isRaining() && data.isThundering()) {
                return "thunder";
            }
            return data.isRaining() ? "rain" : "clear";
        }
        if (level.isThundering()) {
            return "thunder";
        }
        if (level.isRaining()) {
            return "rain";
        }
        return "clear";
    }

    public static com.evmach.modbridge.protocol.v1.Vec3 spawn(ServerLevel level) {
        BlockPos pos = level.getRespawnData().pos();
        return com.evmach.modbridge.protocol.v1.Vec3.newBuilder()
                .setX(pos.getX() + 0.5)
                .setY(pos.getY())
                .setZ(pos.getZ() + 0.5)
                .build();
    }

    /**
     * Protocolo 1.3 ({@code WorldState.save_id}): identidade estável do save = nome da pasta do mundo + "-" +
     * semente em base 36 sem sinal (semente negativa não vira "--"). Só a pasta não basta (todo servidor dedicado usa "world" por padrão) e só a semente também não
     * (dois saves podem ter a mesma). Vale para singleplayer (servidor integrado) e servidor dedicado; pelo relé
     * multiplayer o {@code world.query} é respondido pelo servidor, então o valor é o dele.
     */
    public static String saveId(MinecraftServer server) {
        long seed = server.getWorldGenSettings().options().seed();
        return sanitizeSaveFolder(saveFolder(server)) + "-" + Long.toUnsignedString(seed, 36);
    }

    /**
     * Protocolo 1.3 ({@code WorldState.save_name}): o nome do mundo ({@code LevelName} do level.dat; no dedicado
     * costuma ser o {@code level-name} do server.properties).
     */
    public static String saveName(MinecraftServer server) {
        String name = server.getWorldData().getLevelName();
        return name == null ? "" : name;
    }

    /**
     * Nome da pasta do save: singleplayer = {@code saves/<pasta>}; dedicado = {@code level-name} do
     * server.properties. {@code LevelResource.ROOT} é ".", então {@code getWorldPath} devolve "&lt;pasta&gt;/." e o
     * {@code normalize()} é necessário para o {@code getFileName()} não dar ".".
     */
    static String saveFolder(MinecraftServer server) {
        Path root = server.getWorldPath(LevelResource.ROOT).toAbsolutePath().normalize();
        Path name = root.getFileName();
        return name == null ? "" : name.toString();
    }

    /**
     * Deixa o nome da pasta só com [A-Za-z0-9._-] (o host usa o {@code save_id} como nome de pasta): tira acentos,
     * troca o resto por "_", corta pontos/sublinhados das pontas e limita o tamanho. Se não sobrar nada (ex.: nome
     * só com caracteres não latinos), vira "save-" + hash do nome original, para não colidir com outro save.
     */
    static String sanitizeSaveFolder(String raw) {
        String source = raw == null ? "" : raw;
        String plain = Normalizer.normalize(source, Normalizer.Form.NFD).replaceAll("\\p{M}+", "");
        StringBuilder out = new StringBuilder(Math.min(plain.length(), SAVE_FOLDER_MAX));
        for (int i = 0; i < plain.length() && out.length() < SAVE_FOLDER_MAX; i++) {
            char c = plain.charAt(i);
            boolean safe = (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9')
                    || c == '.' || c == '_' || c == '-';
            out.append(safe ? c : '_');
        }
        int start = 0;
        int end = out.length();
        while (start < end && (out.charAt(start) == '.' || out.charAt(start) == '_')) {
            start++;
        }
        while (end > start && (out.charAt(end - 1) == '.' || out.charAt(end - 1) == '_')) {
            end--;
        }
        String folder = out.substring(start, end);
        return folder.isEmpty() ? "save-" + Integer.toHexString(source.hashCode()) : folder;
    }

    /** Estado do mundo para o nível informado. */
    public static WorldState state(MinecraftServer server, ServerLevel level) {
        long clockTicks = clockTicks(level);
        WorldState.Builder b = WorldState.newBuilder()
                .setWorld(id(level))
                .setTimeOfDayMs(Math.floorMod(clockTicks, DAY_TICKS) * MS_PER_TICK)
                .setDayLengthMs(DAY_LENGTH_MS)
                .setGameTimeMs(level.getGameTime() * MS_PER_TICK)
                .setWeather(weather(level))
                .setSpawn(spawn(level))
                // Protocolo 1.3: identidade do save, a mesma em todas as dimensões.
                .setSaveId(saveId(server))
                .setSaveName(saveName(server));
        for (ResourceKey<Level> key : server.levelKeys()) {
            b.addWorlds(key.identifier().toString());
        }
        b.putExtra("day", Values.of(Math.floorDiv(clockTicks, DAY_TICKS)));
        b.putExtra("clock_ticks", Values.of(clockTicks));
        b.putExtra("has_own_clock", Values.of(level.dimensionType().defaultClock().isPresent()));
        b.putExtra("difficulty", Values.of(level.getDifficulty().getSerializedName()));
        // Nível visual (interpolado a cada tick), diferente do estado autoritativo em `weather`.
        b.putExtra("rain_visible", Values.of(level.isRaining()));
        b.putExtra("thunder_visible", Values.of(level.isThundering()));
        b.putExtra("dedicated", Values.of(server.isDedicatedServer()));
        return b.build();
    }
}
