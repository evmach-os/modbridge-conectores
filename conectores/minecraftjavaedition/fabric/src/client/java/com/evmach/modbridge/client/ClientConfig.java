package com.evmach.modbridge.client;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.attribute.FileTime;
import java.util.concurrent.TimeUnit;

import com.evmach.modbridge.core.Log;
import com.google.gson.GsonBuilder;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;

import net.minecraft.client.Minecraft;

/**
 * {@code config/modbridge-client.json}: preferências deste jogador. Criado com os padrões no primeiro uso e relido quando
 * o arquivo muda. Só na thread do cliente.
 */
public final class ClientConfig {
    public static final String FILE_NAME = "modbridge-client.json";
    private static final long CHECK_NANOS = TimeUnit.SECONDS.toNanos(2);

    private static boolean voiceEffects = true;
    private static boolean checked;
    private static long lastCheck;
    private static FileTime loaded;

    private ClientConfig() {
    }

    /** Parede que abafa e eco do lugar na voz das companheiras (padrão true). */
    public static boolean voiceEffects(Minecraft minecraft) {
        long now = System.nanoTime();
        if (!checked || now - lastCheck > CHECK_NANOS) {
            checked = true;
            lastCheck = now;
            refresh(minecraft.gameDirectory.toPath().resolve("config").resolve(FILE_NAME));
        }
        return voiceEffects;
    }

    private static void refresh(Path file) {
        try {
            if (!Files.exists(file)) {
                if (loaded == null) {
                    create(file);
                }
                return;
            }
            FileTime modified = Files.getLastModifiedTime(file);
            if (modified.equals(loaded)) {
                return;
            }
            loaded = modified; // inválido: avisa uma vez e espera o arquivo mudar
            JsonElement value = JsonParser.parseString(Files.readString(file, StandardCharsets.UTF_8))
                    .getAsJsonObject().get("voiceEffects");
            voiceEffects = value == null || value.getAsBoolean();
        } catch (IOException | RuntimeException e) {
            Log.warnRateLimited("client-config", 60_000L, "config do cliente inválida em {}: {} (mantendo a anterior)",
                    file.toAbsolutePath(), e.toString());
        }
    }

    private static void create(Path file) throws IOException {
        JsonObject o = new JsonObject();
        o.addProperty("formatVersion", 1);
        o.addProperty("voiceEffects", voiceEffects);
        Files.createDirectories(file.getParent());
        Files.writeString(file, new GsonBuilder().setPrettyPrinting().create().toJson(o) + System.lineSeparator(),
                StandardCharsets.UTF_8);
        loaded = Files.getLastModifiedTime(file);
    }
}
