package com.evmach.modbridge.client;

import com.evmach.modbridge.client.hooks.ClientHooks;
import com.evmach.modbridge.core.Log;
import com.evmach.modbridge.features.client.FeaturesClient;

import net.fabricmc.api.ClientModInitializer;

/**
 * Ponto de entrada "client" do Fabric. Adaptador fino: a lógica do lado cliente fica em
 * {@link ClientRuntime}/{@link PlayerController}, acionada pelos mixins via {@link ClientHooks}.
 */
public final class ModBridgeClient implements ClientModInitializer {
    @Override
    public void onInitializeClient() {
        try {
            FeaturesClient.init();
        } catch (RuntimeException | LinkageError e) {
            Log.error("FeaturesClient.init falhou; renderer do companheiro indisponível: {}", e.toString());
        }
        ClientHooks.install();
    }
}
