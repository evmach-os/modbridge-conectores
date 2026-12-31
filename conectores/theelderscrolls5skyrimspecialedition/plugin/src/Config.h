// Config.h — ModBridge.toml (Data\SKSE\Plugins\ModBridge.toml). O mesmo arquivo vai para o mb-shim (configPath), que lê
// [link] address/enabled e [log] level/path; as outras seções são do plugin.
#pragma once

#include <map>
#include <string>

namespace mb {

struct Config {
	bool linkEnabled = true;
	std::string linkAddress;      // vazio = padrão do mb-shim (modbridge.toml, MODBRIDGE_GAMELINK, 127.0.0.1:47800)
	std::string logLevel = "info";
	int snapshotPeriodMs = 50;
	double trackRadiusM = 64.0;
	// [dev] autostart: comando de console executado uma vez no menu principal (ex.: "coc WhiterunOrigin").
	std::string devAutostart;
	// [dev] autostart_world: comandos de console (separados por ";") executados uma vez, no mundo, logo depois do
	// autostart. O ambiente de teste usa para não ligar o modo sobrevivência (Creation) no personagem novo.
	std::string devAutostartWorld;
	int devAutostartDelayMs = 3000;
	// [game] allow_remote_desktop (antes [dev], o nome antigo ainda vale): o jogo recusa abrir numa sessão de Área de
	// Trabalho Remota ("This application cannot be run from remote desktop"). true = o plugin responde 0 a
	// GetSystemMetrics(SM_REMOTESESSION) para o executável. O Studio liga pelo cartão do Skyrim.
	bool allowRemoteDesktop = false;
	// [dev] declare_unverified: declara no Hello também as capacidades companion.* ainda não verificadas em jogo (para
	// rodar os roteiros de verificação). Fora do modo dev, só entra o que está na lista de verificadas (Companion.cpp).
	bool devDeclareUnverified = false;
	// [dev] cloth_reload: relê o <avatar>.physics.json em jogo quando o arquivo muda (conferido a cada 1 s; Cloth.cpp).
	bool devClothReload = false;
	// [dev] chat_input: a mensagem de chat "//press <evento> [ms]" aperta um evento de controle do jogo (ex.: "Toggle POV",
	// "Activate") e "//close <menu>" fecha um menu (ex.: "Dialogue Menu"), tudo por dentro do jogo. Os roteiros de teste
	// rodam com o jogo sem foco, atrás das outras janelas: nada de teclado ou mouse reais.
	bool devChatInput = false;
	// [avatar] cloth_physics: física de tecido (saia/abas) dos avatares que trazem <nome>.physics.json (Cloth.cpp).
	bool clothPhysics = true;

	// [avatar] mouth: como a boca de Lucy e Kael mexe com a voz (<nome>.mouth.json, Mouth.cpp): "bones" = mandíbula e
	// lábios; "texture" = cinco desenhos de boca por cima; "off" = parada.
	std::string mouthMode = "bones";
	// [avatar] npc_face: rosto dos personagens do jogo (e da companheira sem avatar) mexe com a voz, pelos fonemas do jogo.
	bool npcFace = true;

	// [voice] (Voice.cpp): o som da voz da companheira sai do jogo. enabled = false tira a capacidade companion.voice do
	// Hello e o Studio volta a tocar no PC.
	bool voiceEnabled = true;
	double voiceVolume = 1.0;          // ganho próprio, além do volume de voz do jogo
	bool voiceGameVolume = true;       // segue o volume de voz (e o geral) das opções do jogo
	bool voiceSpatial = true;          // direção pela câmera; false = no centro, só com a distância
	bool voiceDistanceFilter = true;   // perde agudos com a distância
	bool voicePause = true;            // para com o jogo pausado
	bool voiceOcclusion = true;        // parede no meio abafa
	bool voiceReverb = true;           // eco do lugar

	// [game] text_codepage: página de código dos textos do jogo que não são UTF-8 (Text.cpp).
	int textCodepage = 1252;
	// [game] resolve_quest_text: <Alias=…> e <Global=…> das missões resolvidos pela função do próprio jogo. false = texto
	// cru (o host tem a reserva dele).
	bool resolveQuestText = true;
	// [dev] quest_log: texto cru das missões no log (antes e depois de resolver).
	bool devQuestLog = false;

	// [coop] (Coop.cpp): co-op entre computadores. enabled = false tira as capacidades coop.* e recusa os comandos.
	bool coopEnabled = true;
	std::string coopGotoKey = "F7";    // atalho "ir até o host da sala" (F1 a F24, letra ou número; vazio = sem atalho)

	std::wstring path;            // caminho do arquivo lido (vazio se não existe)

	static Config Load(const std::wstring& path);
};

// TOML mínimo: [seção], chave = "texto" | número | true/false, comentários com #. Chaves achatadas "seção.chave".
std::map<std::string, std::string> ParseTomlFlat(const std::string& text);

}  // namespace mb
