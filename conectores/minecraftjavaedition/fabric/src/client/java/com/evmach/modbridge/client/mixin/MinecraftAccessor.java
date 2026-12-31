package com.evmach.modbridge.client.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.gen.Invoker;

import net.minecraft.client.Minecraft;

/** Ataque "no que estiver na mira", igual ao clique esquerdo (Minecraft#startAttack é privado). */
@Mixin(Minecraft.class)
public interface MinecraftAccessor {
    @Invoker("startAttack")
    boolean modbridge$startAttack();
}
