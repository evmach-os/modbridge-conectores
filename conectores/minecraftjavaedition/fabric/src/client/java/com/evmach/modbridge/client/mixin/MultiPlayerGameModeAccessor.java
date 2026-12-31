package com.evmach.modbridge.client.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.gen.Invoker;

import net.minecraft.client.multiplayer.MultiPlayerGameMode;

/**
 * Avisa o servidor do slot selecionado na hora (ServerboundSetCarriedItemPacket), como o vanilla faz
 * antes de usar/atacar: select_slot seguido de swap_hands no mesmo tick troca o slot certo
 * (MultiPlayerGameMode#ensureHasSentCarriedItem é privado).
 */
@Mixin(MultiPlayerGameMode.class)
public interface MultiPlayerGameModeAccessor {
    @Invoker("ensureHasSentCarriedItem")
    void modbridge$ensureHasSentCarriedItem();
}
