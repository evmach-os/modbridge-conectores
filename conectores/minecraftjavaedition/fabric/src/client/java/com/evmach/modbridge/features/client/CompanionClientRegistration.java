package com.evmach.modbridge.features.client;

import com.evmach.modbridge.features.client.mixin.EntityRenderersAccessor;
import com.evmach.modbridge.features.companion.CompanionEntities;
import com.evmach.modbridge.features.companion.CompanionEntity;
import net.minecraft.client.core.registries.BuiltInClientRegistries;
import net.minecraft.client.renderer.entity.EntityRendererProvider;
import net.minecraft.core.Registry;
import net.minecraft.world.entity.EntityType;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;

/**
 * Registro do renderer sem Fabric API. No 26.x os renderers ficam no registro cliente
 * {@code BuiltInClientRegistries.ENTITY_RENDERER}, preenchido por {@code EntityRenderers.bootstrap}
 * e congelado em {@code ClientBootstrap.bootstrap()} — antes do ClientModInitializer. Por isso o
 * registro é feito no fim de {@code EntityRenderers.bootstrap} (EntityRenderersMixin), via o
 * invoker de {@code EntityRenderers.register}.
 */
public final class CompanionClientRegistration {
    private static final Logger LOG = LoggerFactory.getLogger("modbridge-features");

    private CompanionClientRegistration() {
    }

    /** Chamado pelo EntityRenderersMixin enquanto o registro ainda está aberto. */
    public static void registerRenderer(Registry<EntityRendererProvider<?>> registry) {
        EntityType<CompanionEntity> type = CompanionEntities.type();
        if (type == null) {
            LOG.error("[ModBridge] renderer do companheiro não registrado: o tipo modbridge:companion não existe");
            return;
        }
        if (registry.containsKey(CompanionEntities.ID)) {
            return;
        }
        EntityRenderersAccessor.modbridge$register(registry, type, CompanionRenderer::new);
    }

    /**
     * Confere (no ClientModInitializer) se o renderer está registrado; se não estiver e o registro
     * ainda estiver aberto (ex.: com Fabric API, que adia o congelamento), registra agora.
     */
    public static void ensureRegistered() {
        if (BuiltInClientRegistries.ENTITY_RENDERER.containsKey(CompanionEntities.ID)) {
            return;
        }
        try {
            registerRenderer(BuiltInClientRegistries.ENTITY_RENDERER);
            LOG.info("[ModBridge] renderer do companheiro registrado tardiamente");
        } catch (RuntimeException e) {
            LOG.error("[ModBridge] não foi possível registrar o renderer do companheiro (registro congelado?)", e);
        }
    }
}
