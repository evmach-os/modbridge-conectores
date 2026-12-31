package com.evmach.modbridge.core;

import java.util.ArrayList;
import java.util.List;

import com.evmach.modbridge.features.companion.CompanionSkins;
import com.evmach.modbridge.protocol.v1.Capability;
import com.evmach.modbridge.server.WorldObjects;
import com.evmach.modbridge.server.relay.VoiceRelay;

/** Capacidades declaradas no Hello de cada lado (docs/CONTRACTS.md §4 e §6 "Minecraft: lados"). */
public final class Capabilities {
    /** Convenção de ângulos do Minecraft, publicada em params["convention"] de player.look. */
    public static final String LOOK_CONVENTION =
            "minecraft: yaw em graus, 0 = +Z (sul), 90 = -X (oeste), cresce no sentido horário visto de cima; "
                    + "pitch em graus, -90 = para cima, +90 = para baixo";
    /** Slots da barra de atalhos (Inventory.SELECTION_SIZE), em params["hotbar_size"] de player.inventory/equip. */
    public static final int HOTBAR_SIZE = 9;
    /** Fome máxima (FoodConstants.MAX_FOOD), em params["max_food"] de player.inventory. */
    public static final int MAX_FOOD = 20;
    /** Mochila do companheiro (CompanionEntity.BACKPACK_SIZE), em params["backpack_size"] de companion.inventory. */
    public static final int COMPANION_BACKPACK_SIZE = 36;
    /** Protocolo 1.6: mesa de trabalho usada pelo craft (CompanionCraftTask), em params de companion.craft. */
    public static final double COMPANION_CRAFT_TABLE_RADIUS = 4.0;
    /** Protocolo 1.8: alcance do break_block do companheiro (m, dos olhos ao centro do bloco), em companion.dig. */
    public static final double COMPANION_DIG_REACH = 5.0;
    /** Protocolo 1.8: máximo de células por get_blocks, em world.blocks. */
    public static final int WORLD_BLOCKS_MAX_CELLS = 32768;
    /** Protocolo 1.7: mesa (craft 3x3) e fornalha (smelt) do piloto automático, a até isto do jogador (player.tasks). */
    public static final double PLAYER_TASK_STATION_RADIUS = 4.0;
    /** Protocolo 1.7: distância (m, em linha reta) até onde o path procura; mais longe, devolve o trecho até lá. */
    public static final double PLAYER_PATH_MAX_DISTANCE = 128.0;

    /** Protocolo 1.9: raio padrão do wait com sandbox do companheiro (m), em companion.control. */
    public static final double COMPANION_WAIT_RADIUS = 6.0;
    /** Protocolo 1.9: alcance do interact do companheiro (m, dos olhos ao centro do bloco/entidade). */
    public static final double COMPANION_INTERACT_REACH = 3.0;
    /** Protocolo 1.9: mais longe que isto (m) do companheiro, o interact recusa com reason "too_far". */
    public static final double COMPANION_INTERACT_MAX_DISTANCE = 48.0;
    /** Protocolo 1.9: alvo vazio do interact = o objeto mais perto à frente dele, a até isto (m). */
    public static final double COMPANION_INTERACT_SEARCH_RADIUS = 4.0;

    /** Protocolo 1.7: alcance de quebrar/colocar do piloto automático do cliente (m, dos olhos ao bloco). */
    public static final double PLAYER_AUTOPILOT_REACH = 4.5;
    /** Protocolo 1.7: maior queda que o walk/collect do cliente aceita (blocos; mais que isto para antes da beira). */
    public static final int PLAYER_AUTOPILOT_MAX_FALL = 3;
    /** Protocolo 1.7: sem avançar por isto (ms), o walk termina com reason "stuck". */
    public static final long PLAYER_AUTOPILOT_STUCK_MS = 3000L;

    private static final String[] CLIENT = {
            "player.movement", "player.look", "player.jump", "player.use_item", "player.attack", "player.chat",
            // Protocolo 1.3: inventário do protagonista (get_inventory) e equipar (select_slot, swap_hands).
            "player.inventory", "player.equip",
            // Protocolo 1.7: piloto automático do protagonista no cliente (teclas e mira: walk, mine_block, place,
            // eat, collect e o stop delas; features/client/autopilot). Protocolo 1.9: activate (clique direito).
            "player.autopilot",
    };

    private static final String[] SERVER = {
            "player.query", "player.teleport",
            // Protocolo 1.7: tarefas do piloto automático no servidor (path, craft, smelt e o stop delas; scan
            // aposentado no 1.8).
            "player.tasks",
            "world.query", "world.time", "world.weather", "world.block", "world.spawn", "world.despawn",
            // Protocolo 1.8: leitura de blocos de uma região (get_blocks), o "olho" do host.
            "world.blocks",
            // Complemento do 1.9: objetos por perto (get_objects): portas, baús, estações, luzes, camas, itens.
            "world.objects",
            "npc.query", "npc.goals", "npc.move_to", "npc.follow", "npc.attack", "npc.look_at", "npc.animation", "npc.say",
            "companion.spawn", "companion.control",
            // Protocolo 1.4: inventário/equipamento do companheiro (get_companion_inventory, equip).
            "companion.inventory",
            // Protocolo 1.6: craft/place (companion.craft). Protocolo 1.8: break_block (companion.dig; walk é
            // companion.control). companion.mine e companion.explore (mine, explore, obtain, staircase) foram
            // aposentadas no 1.8: decidir onde cavar é do host.
            "companion.craft", "companion.dig",
            // Protocolo 1.9 (§22.3): interact (porta, alçapão, portão, alavanca, botão, baú) e appearance (preset de
            // cores do corpo). wait usa companion.control. companion.abilities não é declarada no Minecraft.
            "companion.interact", "companion.appearance",
            // Protocolo 1.10 (§25): voice (o som de uma fala, tocado na posição dela).
            "companion.voice",
            "perception.vision", "perception.hearing",
            "events.entity", "events.perception", "events.companion",
    };

    private Capabilities() {
    }

    public static List<Capability> client() {
        List<Capability> out = new ArrayList<>();
        for (String name : CLIENT) {
            Capability.Builder b = Capability.newBuilder().setName(name).setVersion(1);
            if ("player.look".equals(name)) {
                b.putParams("convention", Values.of("minecraft"));
                b.putParams("description", Values.of(LOOK_CONVENTION));
            }
            if ("player.movement".equals(name)) {
                b.putParams("strafe", Values.of("positivo = direita"));
            }
            if ("player.inventory".equals(name) || "player.equip".equals(name)) {
                // Barra de atalhos do Minecraft: slots 0-8 (teclas 1 a 9).
                b.putParams("hotbar_size", Values.of(HOTBAR_SIZE));
            }
            if ("player.inventory".equals(name)) {
                b.putParams("max_food", Values.of(MAX_FOOD));
            }
            if ("player.autopilot".equals(name)) {
                b.putParams("actions", Values.of("walk,mine_block,place,eat,collect,activate,stop"));
                b.putParams("reach_m", Values.of(PLAYER_AUTOPILOT_REACH));
                b.putParams("max_fall_blocks", Values.of(PLAYER_AUTOPILOT_MAX_FALL));
                b.putParams("stuck_ms", Values.of(PLAYER_AUTOPILOT_STUCK_MS));
                b.putParams("default_arrive_m", Values.of(0.5));
                b.putParams("default_collect_radius_m", Values.of(8.0));
                b.putParams("max_collect_radius_m", Values.of(24.0));
                b.putParams("place_faces", Values.of("up,down,north,south,east,west"));
                b.putParams("events", Values.of("player.task_progress,player.task_finished"));
            }
            out.add(b.build());
        }
        return out;
    }

    public static List<Capability> server() {
        List<Capability> out = new ArrayList<>();
        for (String name : SERVER) {
            Capability.Builder b = Capability.newBuilder().setName(name).setVersion(1);
            if ("world.query".equals(name)) {
                // Vec3 vai nas coordenadas nativas do jogo (docs/CONTRACTS.md §12).
                b.putParams("up_axis", Values.of("y"));
                b.putParams("day_length_ms", Values.of(1_200_000L));
                // O tick 0 do dia do Minecraft é o nascer do sol (06:00): a IA e as UIs convertem com isto.
                b.putParams("day_start_hour", Values.of(6L));
            }
            if ("player.tasks".equals(name)) {
                b.putParams("actions", Values.of("path,craft,smelt,stop"));
                b.putParams("table_radius_m", Values.of(PLAYER_TASK_STATION_RADIUS));
                b.putParams("furnace_radius_m", Values.of(PLAYER_TASK_STATION_RADIUS));
                b.putParams("max_path_distance_m", Values.of(PLAYER_PATH_MAX_DISTANCE));
                b.putParams("fuels", Values.of("coal,charcoal,planks,logs"));
                b.putParams("events", Values.of("player.task_progress,player.task_finished"));
            }
            if ("companion.inventory".equals(name)) {
                b.putParams("backpack_size", Values.of(COMPANION_BACKPACK_SIZE));
                b.putParams("slots", Values.of("main,off,head,chest,legs,feet"));
            }
            if ("companion.craft".equals(name)) {
                b.putParams("actions", Values.of("craft,place"));
                b.putParams("table_radius_m", Values.of(COMPANION_CRAFT_TABLE_RADIUS));
                b.putParams("max_count", Values.of(64L));
                // Complemento do 1.9: craft.station aceita (mesa: receitas de bancada; furnace: funde o que carrega).
                b.putParams("stations", Values.of("crafting_table,furnace"));
            }
            if ("companion.dig".equals(name)) {
                b.putParams("actions", Values.of("break_block"));
                b.putParams("reach_m", Values.of(COMPANION_DIG_REACH));
            }
            if ("companion.control".equals(name)) {
                b.putParams("walk_default_arrive_m", Values.of(0.5));
                b.putParams("walk_max_fall_blocks", Values.of(3L));
                // Protocolo 1.9: wait (para; com sandbox, passeia no raio).
                b.putParams("wait_default_radius_m", Values.of(COMPANION_WAIT_RADIUS));
            }
            if ("companion.interact".equals(name)) {
                b.putParams("kinds", Values.of("door,trapdoor,gate,lever,button,container,npc,other"));
                b.putParams("reach_m", Values.of(COMPANION_INTERACT_REACH));
                b.putParams("max_distance_m", Values.of(COMPANION_INTERACT_MAX_DISTANCE));
                b.putParams("search_radius_m", Values.of(COMPANION_INTERACT_SEARCH_RADIUS));
            }
            if ("companion.appearance".equals(name)) {
                // Os nomes aceitos pela ação appearance: "default" + a paleta do CompanionExpression.skin.
                b.putParams("avatars", Values.ofStrings(CompanionSkins.avatars()));
                b.putParams("default", Values.of(CompanionSkins.DEFAULT));
            }
            if ("companion.voice".equals(name)) {
                b.putParams("codec", Values.of(VoiceRelay.CODEC));
                b.putParams("sample_rate", Values.of((long) VoiceRelay.MAX_SAMPLE_RATE));
                b.putParams("max_piece_bytes", Values.of((long) VoiceRelay.MAX_PIECE_BYTES));
                b.putParams("max_seconds", Values.of((long) VoiceRelay.MAX_SECONDS));
                b.putParams("default_range_m", Values.of(VoiceRelay.DEFAULT_RANGE_M));
                b.putParams("max_range_m", Values.of(VoiceRelay.MAX_RANGE_M));
            }
            if ("world.objects".equals(name)) {
                b.putParams("max_radius_m", Values.of(WorldObjects.MAX_RADIUS));
                b.putParams("default_radius_m", Values.of(WorldObjects.DEFAULT_RADIUS));
                b.putParams("max_limit", Values.of((long) WorldObjects.MAX_LIMIT));
                b.putParams("kinds", Values.ofStrings(WorldObjects.KINDS));
                b.putParams("stations", Values.ofStrings(WorldObjects.STATIONS));
            }
            if ("world.blocks".equals(name)) {
                b.putParams("max_cells", Values.of((long) WORLD_BLOCKS_MAX_CELLS));
                b.putParams("info", Values.of("solid,passable,liquid,dangerous,falls,replaceable,hardness,tool,tier,drop,tags"));
            }
            out.add(b.build());
        }
        return out;
    }
}
