package com.evmach.modbridge.client.resources;

import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.Optional;

import com.evmach.modbridge.core.Log;

import net.fabricmc.loader.api.FabricLoader;
import net.fabricmc.loader.api.ModContainer;
import net.minecraft.network.chat.Component;
import net.minecraft.server.packs.PackLocationInfo;
import net.minecraft.server.packs.PackSelectionConfig;
import net.minecraft.server.packs.PathPackResources;
import net.minecraft.server.packs.repository.Pack;
import net.minecraft.server.packs.repository.PackCompatibility;
import net.minecraft.server.packs.repository.PackSource;
import net.minecraft.world.flag.FeatureFlagSet;

/**
 * Carregador de recursos próprio: expõe os assets do mod (textura do companheiro, idiomas) como um
 * resource pack obrigatório do cliente.
 *
 * <p>O Fabric Loader sozinho não registra os assets dos mods como pack; quem faz isso é o
 * {@code fabric-resource-loader} do Fabric API. Como o ModBridge precisa funcionar só com Loader +
 * Mixin, este pack é criado aqui. Com o Fabric API presente, ele já cuida disso e nada é criado.
 */
public final class ModResourcePacks {
    private static final String MOD_ID = "modbridge";

    private ModResourcePacks() {
    }

    /** Packs a adicionar ao repositório de recursos do cliente (vazio se o Fabric API já os provê). */
    public static List<Pack> create() {
        FabricLoader loader = FabricLoader.getInstance();
        if (loader.isModLoaded("fabric-resource-loader-v0") || loader.isModLoaded("fabric-resource-loader-v1")) {
            return List.of();
        }
        Optional<ModContainer> mod = loader.getModContainer(MOD_ID);
        if (mod.isEmpty()) {
            return List.of();
        }
        List<Pack> packs = new ArrayList<>();
        for (Path root : mod.get().getRootPaths()) {
            if (!Files.isDirectory(root.resolve("assets"))) {
                continue;
            }
            String id = packs.isEmpty() ? MOD_ID : MOD_ID + "_" + packs.size();
            PackLocationInfo info = new PackLocationInfo(id, Component.literal("ModBridge"), PackSource.BUILT_IN,
                    Optional.empty());
            Pack.Metadata metadata = new Pack.Metadata(Component.literal("Recursos do ModBridge"),
                    PackCompatibility.COMPATIBLE, FeatureFlagSet.of(), List.of());
            // Obrigatório e no topo: sempre selecionado, sem depender do options.txt.
            PackSelectionConfig selection = new PackSelectionConfig(true, Pack.Position.TOP, false);
            packs.add(new Pack(info, new PathPackResources.PathResourcesSupplier(root), metadata, selection));
        }
        if (packs.isEmpty()) {
            Log.warn("nenhuma pasta assets/ encontrada no mod; textura e idiomas do companheiro indisponíveis");
        } else {
            Log.info("resource pack próprio registrado ({} raiz(es)); Fabric API não é necessário", packs.size());
        }
        return packs;
    }
}
