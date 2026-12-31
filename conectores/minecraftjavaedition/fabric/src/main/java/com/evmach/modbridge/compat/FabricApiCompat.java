package com.evmach.modbridge.compat;

import com.evmach.modbridge.core.Log;

import net.fabricmc.loader.api.FabricLoader;

/**
 * Integração opcional com o Fabric API. Esta classe só usa o Fabric Loader; as classes que tocam o
 * Fabric API ficam em {@code compat.fabricapi} e só são carregadas se o módulo estiver presente
 * (sem Fabric API nada delas é resolvido, então não há NoClassDefFoundError).
 */
public final class FabricApiCompat {
    private static final String COMMAND_API = "fabric-command-api-v2";

    private FabricApiCompat() {
    }

    /** true se o Fabric API (que sincroniza registros e tem a própria rede) está instalado. */
    public static boolean isFabricApiPresent() {
        try {
            FabricLoader loader = FabricLoader.getInstance();
            return loader.isModLoaded("fabric-api") || loader.isModLoaded("fabric-networking-api-v1");
        } catch (RuntimeException | LinkageError e) {
            return false;
        }
    }

    public static void init() {
        FabricLoader loader = FabricLoader.getInstance();
        if (!loader.isModLoaded(COMMAND_API)) {
            Log.info("Fabric API ausente: funcionando só com Fabric Loader + Mixin (comando /modbridge desativado)");
            return;
        }
        try {
            registerCommands();
            Log.info("Fabric API presente: comando /modbridge status registrado");
        } catch (RuntimeException | LinkageError e) {
            Log.warn("não foi possível integrar com o Fabric API: {}", e.toString());
        }
    }

    private static void registerCommands() {
        com.evmach.modbridge.compat.fabricapi.StatusCommand.register();
    }
}
