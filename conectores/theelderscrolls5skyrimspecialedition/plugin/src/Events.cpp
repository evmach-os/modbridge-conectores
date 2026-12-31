#include "Events.h"

#include "Coop.h"
#include "Entities.h"
#include "Game.h"
#include "Log.h"
#include "Proto.h"
#include "Runtime.h"
#include "Serialization.h"
#include "Snapshot.h"
#include "Signatures.h"
#include "Text.h"

namespace mb::events {

namespace {

// ---- estruturas dos eventos que o SKSE não declara (layout SE/AE) ----
struct ActorLocationChangeEvent {
	TESObjectREFR* actor;   // 00
	BGSLocation* oldLoc;    // 08
	BGSLocation* newLoc;    // 10
};
// Conferido no 1.7.104 (bytes brutos): +0x00 nulo, +0x08 o falante (TESObjectREFR*), +0x10 o TESTopicInfo.
struct TopicInfoEvent {
	void* unk00;             // 00
	TESObjectREFR* speaker;  // 08
	UInt32 topicInfo;        // 10
	UInt32 type;             // 14 0 = começou, 1 = terminou
	UInt32 topicInfo2;       // 18 (repete o id)
};
struct PackageEvent {
	TESObjectREFR* actor;   // 00
	UInt32 package;         // 08
	UInt32 type;            // 0C 0 = começou, 1 = mudou, 2 = terminou
};
struct EnterBleedoutEvent {
	TESObjectREFR* actor;   // 00
};
struct ActivateEvent {
	TESObjectREFR* object;  // 00
	TESObjectREFR* actor;   // 08
};

struct EquipEvent {
	TESObjectREFR* actor;   // 00
	UInt32 base;            // 08
	UInt32 original;        // 0C
	UInt16 uniqueId;        // 10
	bool equipped;          // 12
};
struct OpenCloseEvent {
	TESObjectREFR* object;  // 00
	TESObjectREFR* actor;   // 08
	bool opened;            // 10
};

// Índices na lista de fontes (ScriptEventSourceHolder; cada fonte tem 0x58 bytes).
enum Source : int {
	kSrcActivate = 1,
	kSrcActorLocationChange = 3,
	kSrcCellAttachDetach = 5,
	kSrcCombat = 8,
	kSrcContainerChanged = 9,
	kSrcDeath = 10,
	kSrcEnterBleedout = 12,
	kSrcEquip = 13,
	kSrcHit = 17,
	kSrcMoveAttachDetach = 23,
	kSrcOpenClose = 26,
	kSrcPackage = 27,
	kSrcQuestStage = 30,
	kSrcTopicInfo = 43,   // CommonLib 42 (SpellCast 40, PlayerBowShot 41, TopicInfo 42) + 1
};

template <class E> EventDispatcher<E>* SourceAt(int index)
{
	auto base = reinterpret_cast<uint8_t*>(GetEventDispatcherList());
	return base ? reinterpret_cast<EventDispatcher<E>*>(base + index * 0x58) : nullptr;
}

template <class E> class Sink : public BSTEventSink<E> {
public:
	explicit Sink(std::function<void(E*)> fn) : m_fn(std::move(fn)) {}
	EventResult ReceiveEvent(E* evn, EventDispatcher<E>*) override
	{
		if (evn) m_fn(evn);
		return kEvent_Continue;
	}

private:
	std::function<void(E*)> m_fn;
};

class MenuSink : public BSTEventSink<MenuOpenCloseEvent> {
public:
	EventResult ReceiveEvent(MenuOpenCloseEvent* evn, EventDispatcher<MenuOpenCloseEvent>*) override;
};

enum class Kind { Death, Hit, Combat, QuestStage, Topic, Location, Package, Bleedout, Activate, Menu };

struct Raw {
	Kind kind;
	UInt32 a = 0, b = 0;   // ids de formas
	UInt32 c = 0, d = 0;   // números
	UInt32 e = 0;
	std::string text;
	int64_t at = 0;        // NowMs
};

std::mutex g_mutex;
std::deque<Raw> g_queue;
std::deque<Raw> g_pendingHits;   // esperam o dano ser aplicado
std::unordered_map<UInt32, int64_t> g_recentDeaths;

UInt32 Fid(const TESForm* f) { return f ? f->formID : 0; }

void Push(Raw r)
{
	r.at = NowMs();
	std::lock_guard lock(g_mutex);
	if (g_queue.size() > 4096) g_queue.pop_front();
	g_queue.push_back(std::move(r));
}

EventResult MenuSink::ReceiveEvent(MenuOpenCloseEvent* evn, EventDispatcher<MenuOpenCloseEvent>*)
{
	if (evn && evn->menuName.data) {
		Raw r{Kind::Menu};
		r.text = evn->menuName.data;
		r.c = evn->opening ? 1 : 0;
		Push(std::move(r));
	}
	return kEvent_Continue;
}

// Sinks vivos até o fim do processo (o jogo guarda os ponteiros).
std::vector<void*> g_sinks;

template <class E> void Add(int index, std::function<void(E*)> fn, const char* what)
{
	auto* src = SourceAt<E>(index);
	if (!src) {
		log::Warn("eventos: fonte {} indisponível", what);
		return;
	}
	auto* sink = new Sink<E>(std::move(fn));
	src->AddEventSink(sink);
	g_sinks.push_back(sink);
}

// ---- tradução --------------------------------------------------------------------------------------------------------

std::string TypeOf(UInt32 id)
{
	TESForm* f = id ? LookupFormByID(id) : nullptr;
	auto ref = f ? DYNAMIC_CAST(f, TESForm, TESObjectREFR) : nullptr;
	return ref ? game::FormKey(game::BaseOf(ref)) : std::string();
}

std::string LocationKind(BGSLocation* loc)
{
	if (!loc) return "wilderness";
	auto kw = DYNAMIC_CAST(loc, TESForm, BGSKeywordForm);
	std::vector<std::string> words;
	if (kw && kw->keywords) {
		for (UInt32 i = 0; i < kw->numKeywords; ++i) {
			if (kw->keywords[i] && kw->keywords[i]->keyword.data) words.emplace_back(kw->keywords[i]->keyword.data);
		}
	}
	auto has = [&](const char* k) {
		for (auto& w : words) {
			if (_stricmp(w.c_str(), k) == 0) return true;
		}
		return false;
	};
	if (has("LocTypeCity")) return "city";
	if (has("LocTypeTown") || has("LocTypeSettlement")) return "town";
	if (has("LocTypeDungeon") || has("LocTypeClearable") || has("LocTypeDraugrCrypt") || has("LocTypeCave") ||
		has("LocTypeMine") || has("LocTypeDwarvenAutomatons") || has("LocTypeBanditCamp"))
		return "dungeon";
	if (has("LocTypeHabitation") || has("LocTypeHouse") || has("LocTypeInn") || has("LocTypeStore") ||
		has("LocTypeCastle") || has("LocTypeTemple") || has("LocTypeJail"))
		return "interior";
	PlayerCharacter* p = game::Player();
	if (p && game::IsInterior(p->parentCell)) return "interior";
	return "other";
}

// Só tipos sem destrutor aqui dentro (SEH).
bool CallReplaceTags(void* fn, BSString* text, TESQuest* q, UInt32 instance)
{
	using Fn = void (*)(BSString*, TESQuest*, UInt32);
	__try {
		reinterpret_cast<Fn>(fn)(text, q, instance);
		return true;
	} __except (EXCEPTION_EXECUTE_HANDLER) {
		return false;
	}
}

// Texto de missão pronto para o host: <Alias=…>, <Global=…> etc. trocados pela função do próprio jogo (a que o diário
// usa, com a instância atual da missão) e em UTF-8. Sem a função, ou se ela falhar uma vez, vai o texto cru: o host tem a
// reserva dele.
std::string QuestText(TESQuest* q, const char* raw, const char* what)
{
	if (!raw || !*raw) return {};
	const Config& cfg = Runtime::Get().config;
	std::string out = raw;
	static bool s_failed = false;
	if (std::strchr(raw, '<') && cfg.resolveQuestText && !s_failed && sig::Has(sig::Id::QuestReplaceTags)) {
		BSString s;
		CALL_MEMBER_FN(&s, Set)(raw, 0);
		const UInt32 instance = *reinterpret_cast<const UInt32*>(reinterpret_cast<const uint8_t*>(q) + 0x50);
		if (CallReplaceTags(sig::As<void*>(sig::Id::QuestReplaceTags), &s, q, instance)) {
			if (const char* t = s.Get(); t && *t) out = t;
		} else {
			s_failed = true;
			log::Warn("missões: a função do jogo que resolve as marcas falhou; os textos vão crus daqui em diante");
		}
	}
	out = text::Utf8(std::move(out));
	if (cfg.devQuestLog) log::Info("[dev] missão {:08X} {}: cru \"{}\" → \"{}\"", q->formID, what, text::Utf8(raw), out);
	return out;
}

std::string QuestObjective(TESQuest* q)
{
	// Objetivo exibido (estado 1 = exibido) de maior índice. BGSQuestObjective: displayText 00, index 1C, state 20.
	std::string best;
	int bestIdx = -1;
	for (auto it = q->objectives.Begin(); !it.End(); ++it) {
		TESQuest::Objective* o = it.Get();
		if (!o) continue;
		UInt8 state = static_cast<UInt8>(o->unk20 & 0xFF);
		if ((state == 1 || state == 3) && o->index > bestIdx && o->displayText.data) {
			bestIdx = o->index;
			best = o->displayText.data;
		}
	}
	return QuestText(q, best.c_str(), "objetivo");
}

// Texto de uma fala (dialogue.line), só de fonte que diz quem fala — nunca o texto de outra pessoa:
// - fala do jogador (escolha no menu de diálogo): o nome do tópico pai do INFO (TESTopic FULL, o texto da opção; uma
//   opção com texto próprio no INFO, RNAM, não fica na memória e sai com o do tópico);
// - fala de NPC: a legenda desse falante no SubtitleManager (handle do falante), e só se for nova: o texto que já
//   estava na legenda dele quando a fala começou (a fala anterior ainda na tela) é descartado. A legenda do HUD não é
//   mais usada (não diz quem fala). "Já estava" = o último texto emitido desse falante, há menos de 10 s (ler a
//   legenda na chegada do evento não serve: a da fala nova às vezes já está lá). O TESTopicInfo não guarda as respostas na memória: sem legenda (legendas gerais
//   desligadas no jogo, fala sem texto) text vai vazio.
// TESTopicInfo (1.7.104, layout conhecido): +0x20 tópico pai (TESTopic*). Conferido pela tabela de formas.
std::string TopicPrompt(UInt32 infoId)
{
	TESForm* f = LookupFormByID(infoId);
	if (!f || f->formType != kFormType_TopicInfo) return {};
	TESForm* topic = *reinterpret_cast<TESForm**>(reinterpret_cast<uint8_t*>(f) + 0x20);
	if (!topic || LookupFormByID(topic->formID) != topic || topic->formType != kFormType_Topic) return {};
	auto t = static_cast<TESTopic*>(topic);
	return text::Utf8(t->fullName.name.data);
}

std::unordered_map<UInt32, std::pair<std::string, int64_t>> g_lastLine;   // falante → último texto emitido, quando

// Legenda nova do falante: a dele no SubtitleManager, se diferente da que estava lá quando a fala começou.
std::string FreshSubtitle(UInt32 speaker, const std::string& stale)
{
	std::string text = game::SubtitleFor(speaker);
	return text == stale ? std::string() : text;
}

void Translate(Raw& r, Runtime& rt)
{
	switch (r.kind) {
		case Kind::Death: {
			auto it = g_recentDeaths.find(r.a);
			if (it != g_recentDeaths.end() && r.at - it->second < 5000) return;
			g_recentDeaths[r.a] = r.at;
			json data = {{"cause", pj::Str(r.b ? "killed" : "unknown")}, {"type", pj::Str(TypeOf(r.a))}};
			if (r.b) data["killer_type"] = pj::Str(TypeOf(r.b));
			rt.Emit("entity.died", game::RefId(r.a), r.b ? game::RefId(r.b) : "", data);
			companion::OnDeath(r.a);
			break;
		}
		case Kind::Hit: {
			auto before = snapshot::LastHealth(r.a);
			Actor* target = game::ActorById(game::RefId(r.a));
			double amount = 0;
			if (before && target) amount = std::max(0.0, double(*before) - game::AvCurrent(target, game::kAV_Health));
			std::string cause = (r.d & TESHitEvent::kFlag_Bash) ? "bash" : "attack";
			if (r.c) {
				if (TESForm* src = LookupFormByID(r.c)) {
					if (src->formType == kFormType_Spell || src->formType == kFormType_Enchantment) cause = "magic";
				}
			}
			if (r.e) cause = "projectile";
			json data = {{"amount", pj::Dbl(amount)}, {"cause", pj::Str(cause)}, {"type", pj::Str(TypeOf(r.a))},
				{"blocked", pj::Bool((r.d & TESHitEvent::kFlag_Blocked) != 0)},
				{"power_attack", pj::Bool((r.d & TESHitEvent::kFlag_PowerAttack) != 0)},
				{"sneak_attack", pj::Bool((r.d & TESHitEvent::kFlag_SneakAttack) != 0)}};
			if (r.c) data["source"] = pj::Str(game::FormKey(LookupFormByID(r.c)));
			if (r.b) data["attacker_type"] = pj::Str(TypeOf(r.b));
			rt.Emit("entity.damaged", game::RefId(r.a), r.b ? game::RefId(r.b) : "", data);
			break;
		}
		case Kind::Combat: {
			// state: 0 sem combate, 1 em combate, 2 procurando
			entities::SetCombatTarget(r.a, r.c == 0 ? 0 : r.b);
			static const char* kStates[] = {"none", "combat", "searching"};
			json data = {{"state", pj::Str(kStates[std::min<UInt32>(r.c, 2)])}, {"type", pj::Str(TypeOf(r.a))}};
			if (r.b && r.c) data["target_type"] = pj::Str(TypeOf(r.b));
			rt.Emit("entity.target_changed", game::RefId(r.a), r.c ? game::RefId(r.b) : "", data);
			break;
		}
		case Kind::QuestStage: {
			TESForm* f = LookupFormByID(r.a);
			auto q = f ? DYNAMIC_CAST(f, TESForm, TESQuest) : nullptr;
			if (!q) return;
			// Data0D8.flags: 1 = rodando, 2 = completa; 0x40 falhou (CommonLib QuestFlag::kFailed).
			UInt16 flags = q->unk0D8.flags;
			std::string state = "objective";
			if (flags & 0x40) state = "failed";
			else if (flags & 2) state = "completed";
			else if (!serial::NoteQuestSeen(r.a)) state = "started";
			json data = {{"quest", pj::Str(game::FormKey(q))}, {"name", pj::Str(QuestText(q, q->fullName.name.data, "nome"))},
				{"stage", pj::Int(r.c)}, {"objective", pj::Str(QuestObjective(q))}, {"state", pj::Str(state)}};
			rt.Emit("quest.updated", "", "", data);
			break;
		}
		case Kind::Topic: {
			if (r.c != 0) return;  // só o começo da fala
			PlayerCharacter* p = game::Player();
			Actor* speaker = game::ActorById(game::RefId(r.a));
			// Ouvinte: o jogador quando o menu de diálogo está aberto com esse NPC; senão vazio.
			std::string target = game::IsMenuOpen("Dialogue Menu") && r.a != Fid(p) ? game::RefId(p) : "";
			TESForm* info = LookupFormByID(r.b);
			// Texto: ver TopicPrompt/FreshSubtitle (o Drain já guardou em r.text o que achou na espera).
			std::string text = r.a == Fid(p) ? TopicPrompt(r.b) : r.text;
			if (text.empty()) log::Debug("dialogue.line sem texto: falante {:08X} info {:08X}", r.a, r.b);
			else g_lastLine[r.a] = {text, NowMs()};
			json data = {{"text", pj::Str(text)}, {"topic", pj::Str(info ? game::FormKey(info) : game::RefId(r.b))},
				{"choice", pj::Bool(r.a == Fid(p))}, {"speaker_name", pj::Str(speaker ? game::RefName(speaker) : "")}};
			rt.Emit("dialogue.line", game::RefId(r.a), target, data);
			break;
		}
		case Kind::Location: {
			PlayerCharacter* p = game::Player();
			if (!p || r.a != p->formID) return;
			TESForm* nf = r.c ? LookupFormByID(r.c) : nullptr;
			TESForm* of = r.b ? LookupFormByID(r.b) : nullptr;
			auto loc = nf ? DYNAMIC_CAST(nf, TESForm, BGSLocation) : nullptr;
			bool first = nf ? serial::NoteLocationVisited(nf->formID) : false;
			json data = {{"location", pj::Str(nf ? game::FormKey(nf) : "")}, {"name", pj::Str(game::FormName(nf))},
				{"kind", pj::Str(LocationKind(loc))}, {"discovered", pj::Bool(first)},
				{"previous", pj::Str(of ? game::FormKey(of) : "")}};
			rt.Emit("location.changed", game::RefId(p), "", data);
			break;
		}
		case Kind::Package:
			// entity.goal_changed sai do snapshot (só atores acompanhados, sem repetir): o evento de pacote do jogo
			// chega para todos os atores carregados, inclusive os longe do jogador.
			break;
		case Kind::Bleedout: companion::OnBleedout(r.a); break;
		case Kind::Activate: companion::OnActivate(r.a, r.b); break;
		case Kind::Menu: companion::OnMenu(r.text, r.c != 0); break;
	}
}

}  // namespace

void Register()
{
	Add<TESDeathEvent>(kSrcDeath, [](TESDeathEvent* e) {
		Push({Kind::Death, Fid(e->source), Fid(e->killer), e->state});
	}, "morte");
	Add<TESHitEvent>(kSrcHit, [](TESHitEvent* e) {
		Raw r{Kind::Hit, Fid(e->target), Fid(e->caster), e->sourceFormID, e->flags, e->projectileFormID};
		coop::NoteStrike(r.a, r.b, e->sourceFormID, e->projectileFormID, e->flags);
		Push(std::move(r));
	}, "golpe");
	Add<TESCombatEvent>(kSrcCombat, [](TESCombatEvent* e) {
		Push({Kind::Combat, Fid(e->source), Fid(e->target), e->state});
	}, "combate");
	Add<TESCellAttachDetachEvent>(kSrcCellAttachDetach, [](TESCellAttachDetachEvent* e) {
		if (e->reference && e->reference->formType == kFormType_Character) game::NoteAttached(e->reference->formID, e->attached != 0);
	}, "célula (attach)");
	Add<TESMoveAttachDetachEvent>(kSrcMoveAttachDetach, [](TESMoveAttachDetachEvent* e) {
		if (e->reference && e->reference->formType == kFormType_Character) game::NoteAttached(e->reference->formID, e->attached != 0);
	}, "célula (move)");
	Add<TESQuestStageEvent>(kSrcQuestStage, [](TESQuestStageEvent* e) {
		Push({Kind::QuestStage, e->formId, 0, e->stage});
	}, "missão");
	Add<TopicInfoEvent>(kSrcTopicInfo, [](TopicInfoEvent* e) {
		Push({Kind::Topic, game::RefFormIdChecked(e->speaker), e->topicInfo, e->type});
	}, "diálogo");
	Add<ActorLocationChangeEvent>(kSrcActorLocationChange, [](ActorLocationChangeEvent* e) {
		Push({Kind::Location, Fid(e->actor), Fid(e->oldLoc), Fid(e->newLoc)});
	}, "local");
	Add<PackageEvent>(kSrcPackage, [](PackageEvent* e) {
		Push({Kind::Package, Fid(e->actor), e->package, e->type});
	}, "pacote");
	Add<EnterBleedoutEvent>(kSrcEnterBleedout, [](EnterBleedoutEvent* e) {
		Push({Kind::Bleedout, Fid(e->actor)});
	}, "sangramento");
	Add<ActivateEvent>(kSrcActivate, [](ActivateEvent* e) {
		coop::NoteActivate(Fid(e->object), Fid(e->actor));
		Push({Kind::Activate, Fid(e->object), Fid(e->actor)});
	}, "ativar");
	// Só o co-op usa estes; sem sala, voltam na hora.
	Add<TESContainerChangedEvent>(kSrcContainerChanged, [](TESContainerChangedEvent* e) {
		coop::NoteContainer(e->fromFormId, e->toFormId, e->itemFormId, e->count, e->toReference);
	}, "inventário");
	Add<EquipEvent>(kSrcEquip, [](EquipEvent* e) { if (coop::Active()) coop::NoteEquip(Fid(e->actor)); }, "equipar");
	Add<OpenCloseEvent>(kSrcOpenClose, [](OpenCloseEvent* e) {
		if (coop::Active()) coop::NoteDoor(Fid(e->object), Fid(e->actor), e->opened);
	}, "abrir/fechar");

	if (MenuManager* mm = MenuManager::GetSingleton()) {
		auto* sink = new MenuSink();
		mm->MenuOpenCloseEventDispatcher()->AddEventSink(sink);
		g_sinks.push_back(sink);
	}
	log::Info("eventos do jogo registrados ({} sinks)", g_sinks.size());
}

void Drain(int64_t nowMs)
{
	std::deque<Raw> batch;
	{
		std::lock_guard lock(g_mutex);
		batch.swap(g_queue);
	}
	Runtime& rt = Runtime::Get();
	const bool inWorld = game::InWorld();
	for (auto& r : batch) {
		if (r.kind == Kind::Hit || r.kind == Kind::Topic) {
			// Fala: guarda a legenda que o falante já tinha (a fala anterior), para não emitir texto velho.
			if (r.kind == Kind::Topic) {
				auto last = g_lastLine.find(r.a);
				r.text = last != g_lastLine.end() && nowMs - last->second.second < 10000 ? last->second.first : std::string();
			}
			g_pendingHits.push_back(std::move(r));
			continue;
		}
		if (!inWorld && r.kind != Kind::Menu) continue;
		Translate(r, rt);
	}
	// Golpe: espera ~120 ms para o dano entrar na vida antes de calcular amount. Fala: espera a legenda nova do
	// falante aparecer (até 3 s; sem legenda — legendas desligadas — sai com text vazio). Uma fala nova do mesmo
	// falante encerra a espera da anterior (sem texto: a legenda já seria a da nova).
	for (auto it = g_pendingHits.begin(); it != g_pendingHits.end();) {
		int64_t age = nowMs - it->at;
		bool due;
		if (it->kind == Kind::Topic) {
			std::string fresh = FreshSubtitle(it->a, it->text);
			bool newer = false;
			for (auto jt = std::next(it); jt != g_pendingHits.end(); ++jt) {
				if (jt->kind == Kind::Topic && jt->a == it->a && jt->c == 0) newer = true;
			}
			due = !fresh.empty() || age >= 3000 || newer || it->c != 0;
			if (due) it->text = fresh;
		} else {
			due = age >= 120;
		}
		if (!due) {
			++it;
			continue;
		}
		Raw r = std::move(*it);
		it = g_pendingHits.erase(it);
		if (inWorld) Translate(r, rt);
	}
	if (g_recentDeaths.size() > 512) g_recentDeaths.clear();
	if (g_lastLine.size() > 256) g_lastLine.clear();
}

void Reset()
{
	std::lock_guard lock(g_mutex);
	g_queue.clear();
	g_pendingHits.clear();
	g_recentDeaths.clear();
}

}  // namespace mb::events
