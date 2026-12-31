package com.evmach.modbridge.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.Unique;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

import com.evmach.modbridge.hooks.ServerHooks;

import net.minecraft.world.entity.LivingEntity;
import net.minecraft.world.entity.Mob;

/** Evento entity.target_changed: compara o alvo antes e depois de Mob#setTarget. */
@Mixin(value = Mob.class, priority = 1100)
public abstract class MobMixin {
    @Unique
    private LivingEntity modbridge$previousTarget;

    @Inject(method = "setTarget(Lnet/minecraft/world/entity/LivingEntity;)V", at = @At("HEAD"))
    private void modbridge$beforeSetTarget(LivingEntity target, CallbackInfo ci) {
        this.modbridge$previousTarget = ((Mob) (Object) this).getTarget();
    }

    @Inject(method = "setTarget(Lnet/minecraft/world/entity/LivingEntity;)V", at = @At("TAIL"))
    private void modbridge$afterSetTarget(LivingEntity target, CallbackInfo ci) {
        LivingEntity before = this.modbridge$previousTarget;
        this.modbridge$previousTarget = null;
        Mob self = (Mob) (Object) this;
        ServerHooks.onTargetSet(self, before, self.getTarget());
    }
}
