#include "Serialization.h"

#include "Coop.h"
#include "Log.h"

#include <objbase.h>

namespace mb::serial {

namespace {
constexpr UInt32 kUniqueId = 'MBRG';
constexpr UInt32 kRecGuid = 'GUID';
constexpr UInt32 kRecName = 'CNAM';
constexpr UInt32 kRecAvatar = 'AVTR';
constexpr UInt32 kRecLocations = 'LOCS';
constexpr UInt32 kRecQuests = 'QSTS';
constexpr UInt32 kRecCoop = 'COOP';   // sala aberta ao salvar: bonecos a apagar se aparecerem ao carregar
constexpr UInt32 kVersion = 1;

SKSESerializationInterface* g_intf = nullptr;
std::mutex g_mutex;
std::string g_guid;
std::string g_companionName;
std::string g_companionAvatar;
std::unordered_set<UInt32> g_locations;
std::unordered_set<UInt32> g_quests;

std::string NewGuid()
{
	GUID g;
	CoCreateGuid(&g);
	char buf[40];
	std::snprintf(buf, sizeof(buf), "%08lx-%04x-%04x-%02x%02x-%02x%02x%02x%02x%02x%02x", g.Data1, g.Data2, g.Data3,
		g.Data4[0], g.Data4[1], g.Data4[2], g.Data4[3], g.Data4[4], g.Data4[5], g.Data4[6], g.Data4[7]);
	return buf;
}

void WriteString(SKSESerializationInterface* s, UInt32 type, const std::string& text)
{
	s->WriteRecord(type, kVersion, text.data(), static_cast<UInt32>(text.size()));
}

void WriteIds(SKSESerializationInterface* s, UInt32 type, const std::unordered_set<UInt32>& ids)
{
	std::vector<UInt32> v(ids.begin(), ids.end());
	s->WriteRecord(type, kVersion, v.data(), static_cast<UInt32>(v.size() * sizeof(UInt32)));
}

void OnSave(SKSESerializationInterface* s)
{
	std::lock_guard lock(g_mutex);
	if (g_guid.empty()) g_guid = NewGuid();
	WriteString(s, kRecGuid, g_guid);
	if (!g_companionName.empty()) WriteString(s, kRecName, g_companionName);
	if (!g_companionAvatar.empty()) WriteString(s, kRecAvatar, g_companionAvatar);
	WriteIds(s, kRecLocations, g_locations);
	WriteIds(s, kRecQuests, g_quests);
	if (auto v = coop::SaveRecord(); !v.empty()) s->WriteRecord(kRecCoop, kVersion, v.data(), static_cast<UInt32>(v.size() * sizeof(UInt32)));
}

void OnRevert(SKSESerializationInterface*)
{
	std::lock_guard lock(g_mutex);
	g_guid.clear();
	g_companionName.clear();
	g_companionAvatar.clear();
	g_locations.clear();
	g_quests.clear();
	coop::LoadRecord({});
}

void OnLoad(SKSESerializationInterface* s)
{
	std::lock_guard lock(g_mutex);
	UInt32 type, version, length;
	while (s->GetNextRecordInfo(&type, &version, &length)) {
		std::vector<char> buf(length);
		if (length) s->ReadRecordData(buf.data(), length);
		if (type == kRecGuid) {
			g_guid.assign(buf.begin(), buf.end());
		} else if (type == kRecName) {
			g_companionName.assign(buf.begin(), buf.end());
		} else if (type == kRecAvatar) {
			g_companionAvatar.assign(buf.begin(), buf.end());
		} else if (type == kRecCoop) {
			std::vector<UInt32> v(buf.size() / 4);
			if (!v.empty()) std::memcpy(v.data(), buf.data(), v.size() * 4);
			// [caído, ref, base...]: a base é de um plugin (o índice pode ter mudado); a referência é 0xFF.
			for (size_t i = 2; i < v.size(); i += 2) {
				UInt32 now = 0;
				v[i] = s->ResolveFormId(v[i], &now) ? now : 0;
			}
			coop::LoadRecord(std::move(v));
		} else if (type == kRecLocations || type == kRecQuests) {
			auto& set = type == kRecLocations ? g_locations : g_quests;
			for (size_t i = 0; i + 4 <= buf.size(); i += 4) {
				UInt32 id;
				std::memcpy(&id, buf.data() + i, 4);
				UInt32 resolved = 0;
				// O índice do plugin pode mudar entre sessões: resolve pela ordem de carga atual.
				if (s->ResolveFormId(id, &resolved)) set.insert(resolved);
			}
		}
	}
	log::Info("co-save: personagem {}", g_guid.empty() ? "(sem GUID)" : g_guid);
}
}  // namespace

void Register(SKSESerializationInterface* intf, PluginHandle handle)
{
	g_intf = intf;
	if (!intf) return;
	intf->SetUniqueID(handle, kUniqueId);
	intf->SetSaveCallback(handle, OnSave);
	intf->SetLoadCallback(handle, OnLoad);
	intf->SetRevertCallback(handle, OnRevert);
}

const std::string& CharacterGuid()
{
	std::lock_guard lock(g_mutex);
	if (g_guid.empty()) g_guid = NewGuid();
	return g_guid;
}

void NewCharacter()
{
	std::lock_guard lock(g_mutex);
	g_guid = NewGuid();
	g_companionName.clear();
	g_companionAvatar.clear();
	g_locations.clear();
	g_quests.clear();
}

std::string CompanionName()
{
	std::lock_guard lock(g_mutex);
	return g_companionName;
}

void SetCompanionName(const std::string& name)
{
	std::lock_guard lock(g_mutex);
	g_companionName = name;
}

std::string CompanionAvatar()
{
	std::lock_guard lock(g_mutex);
	return g_companionAvatar;
}

void SetCompanionAvatar(const std::string& avatar)
{
	std::lock_guard lock(g_mutex);
	g_companionAvatar = avatar;
}

bool NoteLocationVisited(UInt32 formId)
{
	std::lock_guard lock(g_mutex);
	return g_locations.insert(formId).second;
}

bool NoteQuestSeen(UInt32 formId)
{
	std::lock_guard lock(g_mutex);
	return !g_quests.insert(formId).second;
}

}  // namespace mb::serial
