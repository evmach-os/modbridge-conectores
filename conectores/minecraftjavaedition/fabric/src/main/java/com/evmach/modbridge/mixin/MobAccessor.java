package com.evmach.modbridge.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.gen.Accessor;

import net.minecraft.world.entity.Mob;
import net.minecraft.world.entity.ai.goal.GoalSelector;

/** Acesso aos seletores de goals (campos protegidos de Mob), para EntityState.goals. */
@Mixin(Mob.class)
public interface MobAccessor {
    @Accessor("goalSelector")
    GoalSelector modbridge$getGoalSelector();

    @Accessor("targetSelector")
    GoalSelector modbridge$getTargetSelector();
}
