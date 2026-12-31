package com.evmach.modbridge.features.mixin;

import com.evmach.modbridge.features.companion.PlacedBlocks;
import net.minecraft.core.BlockPos;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.block.state.BlockState;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfoReturnable;

/**
 * Blocos do jogador, lado do mundo. {@code Level.setBlock(pos, state, flags, depth)} é o único {@code setBlock} que
 * o {@code Level} declara no 26.4.1 (o de 3 argumentos é default da interface e chama este). Fora de uma colocação de
 * jogador, o custo é uma comparação de referência. {@code Level.destroyBlock}: o bloco saiu, então sai do registro.
 */
@Mixin(Level.class)
public abstract class LevelBlockChangeMixin {
    @Inject(
            method = "setBlock(Lnet/minecraft/core/BlockPos;Lnet/minecraft/world/level/block/state/BlockState;II)Z",
            at = @At("HEAD"))
    private void modbridge$capturePlayerPlace(BlockPos pos, BlockState state, int flags, int maxUpdateDepth,
                                              CallbackInfoReturnable<Boolean> cir) {
        if (PlacedBlocks.isCapturing(this)) {
            PlacedBlocks.captureBefore((Level) (Object) this, pos);
        }
    }

    @Inject(
            method = "destroyBlock(Lnet/minecraft/core/BlockPos;ZLnet/minecraft/world/entity/Entity;I)Z",
            at = @At("RETURN"))
    private void modbridge$forgetDestroyed(BlockPos pos, boolean dropBlock, Entity breaker, int maxUpdateDepth,
                                           CallbackInfoReturnable<Boolean> cir) {
        if (Boolean.TRUE.equals(cir.getReturnValue()) && (Object) this instanceof ServerLevel level) {
            PlacedBlocks.onRemoved(level, pos);
        }
    }
}
