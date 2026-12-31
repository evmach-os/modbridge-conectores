package com.evmach.modbridge;

import com.evmach.modbridge.compat.FabricApiCompat;
import com.evmach.modbridge.core.Log;
import com.evmach.modbridge.core.ModBridgeCore;
import com.evmach.modbridge.features.Features;
import com.evmach.modbridge.server.ServerRuntime;

import net.fabricmc.api.ModInitializer;

/**
 * Ponto de entrada "main" do Fabric. Adaptador fino: toda a lógica fica em
 * {@code com.evmach.modbridge.core}/{@code server}/{@code hooks}, sem tipos do Fabric, para que um
 * ponto de entrada {@code -javaagent} possa ser adicionado depois sem reescrever nada.
 */
public final class ModBridgeMod implements ModInitializer {
    @Override
    public void onInitialize() {
        // 1) Features primeiro: registra a entidade do companheiro, atributos e os handlers dela.
        try {
            Features.init();
        } catch (RuntimeException | LinkageError e) {
            Log.error("Features.init falhou; companheiro/percepção indisponíveis: {}", e.toString());
        }
        // 2) Núcleo e handlers padrão (registerDefault não sobrescreve os da parte features).
        ModBridgeCore.init("fabric");
        ServerRuntime.registerDefaultHandlers();
        // 3) Integração opcional com o Fabric API (só se estiver instalado).
        FabricApiCompat.init();
    }
}
