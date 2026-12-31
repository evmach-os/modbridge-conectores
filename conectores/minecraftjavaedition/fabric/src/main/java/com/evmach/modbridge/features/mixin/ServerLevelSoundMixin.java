package com.evmach.modbridge.features.mixin;

import com.evmach.modbridge.features.perception.SoundTracker;
import net.minecraft.core.Holder;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.sounds.SoundEvent;
import net.minecraft.sounds.SoundSource;
import net.minecraft.world.entity.Entity;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

/**
 * Audição: todos os {@code Level.playSound(...)} do servidor terminam nestas duas sobrecargas de
 * {@code ServerLevel.playSeededSound}, que mandam o pacote de som aos jogadores.
 */
@Mixin(ServerLevel.class)
public abstract class ServerLevelSoundMixin {
    @Inject(
            method = "playSeededSound(Lnet/minecraft/world/entity/Entity;DDDLnet/minecraft/core/Holder;Lnet/minecraft/sounds/SoundSource;FFJ)V",
            at = @At("HEAD"))
    private void modbridge$recordPositionedSound(Entity except, double x, double y, double z, Holder<SoundEvent> sound,
                                                 SoundSource source, float volume, float pitch, long seed, CallbackInfo ci) {
        SoundTracker.record((ServerLevel) (Object) this, except, null, x, y, z, sound, source, volume);
    }

    @Inject(
            method = "playSeededSound(Lnet/minecraft/world/entity/Entity;Lnet/minecraft/world/entity/Entity;Lnet/minecraft/core/Holder;Lnet/minecraft/sounds/SoundSource;FFJ)V",
            at = @At("HEAD"))
    private void modbridge$recordEntitySound(Entity except, Entity sourceEntity, Holder<SoundEvent> sound,
                                             SoundSource source, float volume, float pitch, long seed, CallbackInfo ci) {
        if (sourceEntity != null) {
            SoundTracker.record((ServerLevel) (Object) this, except, sourceEntity, sourceEntity.getX(), sourceEntity.getY(),
                    sourceEntity.getZ(), sound, source, volume);
        }
    }
}
