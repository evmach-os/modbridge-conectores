package com.evmach.modbridge.compat.fabricapi;

import java.util.List;

import com.evmach.modbridge.core.ModBridgeCore;

import net.fabricmc.fabric.api.command.v2.CommandRegistrationCallback;
import net.minecraft.commands.Commands;
import net.minecraft.network.chat.Component;

/**
 * {@code /modbridge status} via Fabric Command API v2. Só é carregada por
 * {@link com.evmach.modbridge.compat.FabricApiCompat} quando o Fabric API está instalado.
 */
public final class StatusCommand {
    private StatusCommand() {
    }

    public static void register() {
        CommandRegistrationCallback.EVENT.register((dispatcher, buildContext, selection) ->
                dispatcher.register(Commands.literal("modbridge")
                        .then(Commands.literal("status").executes(context -> {
                            List<String> lines = ModBridgeCore.statusLines();
                            for (String line : lines) {
                                context.getSource().sendSuccess(() -> Component.literal(line), false);
                            }
                            return lines.size();
                        }))));
    }
}
