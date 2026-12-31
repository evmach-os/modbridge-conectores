package com.evmach.modbridge.client.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

import com.evmach.modbridge.client.voice.VoicePlayer;
import com.mojang.blaze3d.audio.Library;

/** Antes de o jogo destruir o contexto do OpenAL: solta as fontes da voz das companheiras. */
@Mixin(value = Library.class, priority = 1100)
public abstract class AudioLibraryMixin {
    @Inject(method = "cleanup()V", at = @At("HEAD"))
    private void modbridge$onCleanup(CallbackInfo ci) {
        VoicePlayer.onSoundClosing();
    }
}
