package com.evmach.modbridge.features.client;

import org.slf4j.Logger;
import org.slf4j.LoggerFactory;

/** Parte cliente das features (CONTRACTS.md §10.2): renderer e camada de modelo do companheiro. */
public final class FeaturesClient {
    private static final Logger LOG = LoggerFactory.getLogger("modbridge-features");

    private static boolean initialized;

    private FeaturesClient() {
    }

    /**
     * Chamado no ClientModInitializer.onInitializeClient. O renderer e a camada de modelo são
     * registrados por mixins (EntityRenderersMixin, LayerDefinitionsMixin) porque, sem Fabric API,
     * os registros do cliente já estão congelados aqui; este método só confere e, se possível,
     * corrige.
     */
    public static void init() {
        if (initialized) {
            return;
        }
        initialized = true;
        CompanionClientRegistration.ensureRegistered();
        LOG.info("[ModBridge] features do cliente prontas (renderer do companheiro, camada {})", CompanionModel.LAYER);
    }
}
