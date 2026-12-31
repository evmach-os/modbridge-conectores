package com.evmach.modbridge.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

import com.evmach.modbridge.hooks.ServerHooks;

import net.minecraft.server.level.ServerPlayer;
import net.minecraft.world.damagesource.DamageSource;

/** ServerPlayer#die não chama LivingEntity#die: o entity.died de jogadores vem daqui. */
@Mixin(value = ServerPlayer.class, priority = 1100)
public abstract class ServerPlayerMixin {
    @Inject(method = "die(Lnet/minecraft/world/damagesource/DamageSource;)V", at = @At("HEAD"))
    private void modbridge$onPlayerDie(DamageSource source, CallbackInfo ci) {
        ServerPlayer self = (ServerPlayer) (Object) this;
        if (!self.isRemoved()) {
            ServerHooks.onLivingDie(self, source);
        }
    }
}
