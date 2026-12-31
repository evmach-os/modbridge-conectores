package com.evmach.modbridge.features.companion;

import net.minecraft.core.Registry;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.core.registries.Registries;
import net.minecraft.resources.Identifier;
import net.minecraft.resources.ResourceKey;
import net.minecraft.world.entity.EntityType;
import net.minecraft.world.entity.MobCategory;
import net.minecraft.world.entity.ai.attributes.AttributeSupplier;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;

/**
 * Tipo de entidade {@code modbridge:companion} e seus atributos padrão, sem Fabric API.
 *
 * <p>No 26.x os registros embutidos são congelados em {@code Bootstrap.bootStrap()}, antes dos
 * entrypoints do Fabric (a Fabric API adia o congelamento, mas ela é opcional). Por isso o registro
 * acontece no fim do inicializador estático de {@code EntityTypes} (ver
 * {@code features.mixin.EntityTypesMixin}), que roda enquanto o registro ainda aceita entradas.
 * {@link #register()} é idempotente e também é chamado por {@code Features.init()} como garantia.
 */
public final class CompanionEntities {
    private static final Logger LOG = LoggerFactory.getLogger("modbridge-features");

    public static final String TYPE_ID = "modbridge:companion";
    public static final Identifier ID = Identifier.fromNamespaceAndPath("modbridge", "companion");
    public static final ResourceKey<EntityType<?>> KEY = ResourceKey.create(Registries.ENTITY_TYPE, ID);

    private static volatile EntityType<CompanionEntity> companion;
    private static volatile AttributeSupplier attributes;

    private CompanionEntities() {
    }

    /** Registra o tipo (uma vez). Seguro chamar várias vezes. */
    @SuppressWarnings("unchecked")
    public static synchronized void register() {
        if (companion != null) {
            return;
        }
        if (BuiltInRegistries.ENTITY_TYPE.containsKey(KEY)) {
            companion = (EntityType<CompanionEntity>) BuiltInRegistries.ENTITY_TYPE.getValue(KEY);
            return;
        }
        try {
            EntityType<CompanionEntity> type = EntityType.Builder.<CompanionEntity>of(CompanionEntity::new, MobCategory.MISC)
                    .sized(0.6F, 1.8F)
                    .eyeHeight(1.58F)
                    .clientTrackingRange(10)
                    .noLootTable()
                    .build(KEY);
            companion = Registry.register(BuiltInRegistries.ENTITY_TYPE, KEY, type);
            LOG.info("[ModBridge] tipo de entidade {} registrado", ID);
        } catch (RuntimeException e) {
            LOG.error("[ModBridge] não foi possível registrar {} (registro congelado?)", ID, e);
        }
    }

    /** O tipo registrado, ou null se o registro falhou. */
    public static EntityType<CompanionEntity> type() {
        return companion;
    }

    public static boolean isRegistered() {
        return companion != null;
    }

    public static boolean isCompanionType(EntityType<?> type) {
        return type != null && type == companion;
    }

    /** Atributos padrão (vida 40, velocidade 0.3, dano 4, alcance de perseguição 48...). */
    public static AttributeSupplier attributes() {
        AttributeSupplier a = attributes;
        if (a == null) {
            synchronized (CompanionEntities.class) {
                a = attributes;
                if (a == null) {
                    a = CompanionEntity.createAttributes().build();
                    attributes = a;
                }
            }
        }
        return a;
    }
}
