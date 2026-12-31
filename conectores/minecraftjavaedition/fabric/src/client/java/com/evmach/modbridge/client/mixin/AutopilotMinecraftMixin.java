package com.evmach.modbridge.client.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

import com.evmach.modbridge.client.hooks.ClientHooks;

import net.minecraft.client.Minecraft;

/**
 * Piloto automático (protocolo 1.7): enquanto o {@code mine_block} segura o ataque, o
 * {@code Minecraft#continueAttack(boolean)} do vanilla (chamado no fim de {@code handleKeybinds} com "botão esquerdo
 * apertado E mouse capturado") não roda. Sem isto, com a janela sem foco ou o botão físico solto, ele chamaria
 * {@code MultiPlayerGameMode#stopDestroyBlock} todo tick e desfaria a quebra que o piloto conduz pela mesma via
 * ({@code continueDestroyBlock}).
 */
@Mixin(value = Minecraft.class, priority = 1100)
public abstract class AutopilotMinecraftMixin {
    @Inject(method = "continueAttack(Z)V", at = @At("HEAD"), cancellable = true)
    private void modbridge$autopilotContinueAttack(boolean leftClick, CallbackInfo ci) {
        if (ClientHooks.autopilotOwnsAttack()) {
            ci.cancel();
        }
    }
}
