package com.evmach.modbridge.features.client.mixin;

import net.minecraft.client.renderer.entity.EntityRendererProvider;
import net.minecraft.client.renderer.entity.EntityRenderers;
import net.minecraft.core.Registry;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.EntityType;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.gen.Invoker;

/**
 * Acesso a {@code private static EntityRenderers.register(Registry, EntityType, EntityRendererProvider)}
 * (26.4.1), que grava o provider no registro cliente com a chave do tipo de entidade.
 */
@Mixin(EntityRenderers.class)
public interface EntityRenderersAccessor {
    @Invoker("register")
    static <T extends Entity> EntityRendererProvider<T> modbridge$register(Registry<EntityRendererProvider<?>> registry,
                                                                          EntityType<? extends T> type,
                                                                          EntityRendererProvider<T> provider) {
        throw new AssertionError("mixin não aplicado: EntityRenderersAccessor");
    }
}
