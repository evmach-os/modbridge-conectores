package com.evmach.modbridge.client.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

import com.evmach.modbridge.client.hooks.ClientHooks;

import net.minecraft.client.Minecraft;
import net.minecraft.client.MouseHandler;

/**
 * Fim de MouseHandler#handleAccumulatedMovement: chamado todo quadro por Minecraft#runTick (depois
 * dos ticks do quadro e antes de renderFrame), logo depois de o mouse girar o jogador. Avança a mira
 * suave do look; aplicada depois do mouse, a rotação do script prevalece durante o giro. O método
 * tem um único return, então o TAIL roda também com a janela sem foco ou com uma tela aberta.
 */
@Mixin(value = MouseHandler.class, priority = 1100)
public abstract class MouseHandlerMixin {
    @Inject(method = "handleAccumulatedMovement()V", at = @At("TAIL"))
    private void modbridge$afterAccumulatedMovement(CallbackInfo ci) {
        ClientHooks.onFrame(Minecraft.getInstance());
    }
}
