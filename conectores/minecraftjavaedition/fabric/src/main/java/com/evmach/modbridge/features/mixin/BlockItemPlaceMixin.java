package com.evmach.modbridge.features.mixin;

import com.evmach.modbridge.features.companion.PlacedBlocks;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.world.InteractionResult;
import net.minecraft.world.item.BlockItem;
import net.minecraft.world.item.context.BlockPlaceContext;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfoReturnable;

/**
 * Blocos do jogador: toda colocação com item de bloco ({@code BlockItem.place}) feita por um {@link ServerPlayer} no
 * servidor. Entre o começo e o fim, o {@link LevelBlockChangeMixin} anota cada {@code setBlock} (o bloco e a outra
 * metade de portas, camas, plantas altas); no fim, se colocou, o {@link PlacedBlocks} registra o que trocou de bloco.
 * O parceiro e os dispensadores colocam com contexto sem jogador ({@code DirectionalPlaceContext}): não entram.
 */
@Mixin(BlockItem.class)
public abstract class BlockItemPlaceMixin {
    @Inject(
            method = "place(Lnet/minecraft/world/item/context/BlockPlaceContext;)Lnet/minecraft/world/InteractionResult;",
            at = @At("HEAD"))
    private void modbridge$beginPlayerPlace(BlockPlaceContext context, CallbackInfoReturnable<InteractionResult> cir) {
        if (context.getPlayer() instanceof ServerPlayer && context.getLevel() instanceof ServerLevel level) {
            PlacedBlocks.beginPlayerPlace(level);
        }
    }

    @Inject(
            method = "place(Lnet/minecraft/world/item/context/BlockPlaceContext;)Lnet/minecraft/world/InteractionResult;",
            at = @At("RETURN"))
    private void modbridge$endPlayerPlace(BlockPlaceContext context, CallbackInfoReturnable<InteractionResult> cir) {
        if (context.getPlayer() instanceof ServerPlayer && context.getLevel() instanceof ServerLevel level) {
            InteractionResult result = cir.getReturnValue();
            PlacedBlocks.endPlayerPlace(level, result != null && result.consumesAction());
        }
    }
}
