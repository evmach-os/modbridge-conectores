#include "Shim.h"

#include "Log.h"

namespace mb {

namespace {
std::string Take(char* s)
{
	if (!s) return {};
	std::string out(s);
	mb_shim_free(s);
	return out;
}
}  // namespace

bool Shim::Create(const json& config)
{
	Destroy();
	m_shim = mb_shim_create(config.dump().c_str());
	return m_shim != nullptr;
}

void Shim::Destroy()
{
	if (m_shim) {
		log::AttachShim(nullptr);
		mb_shim_destroy(m_shim);
		m_shim = nullptr;
	}
}

std::string Shim::SessionId() const
{
	if (!m_shim) return {};
	// O id só muda quando reconecta; consulta no máximo a cada 500 ms.
	int64_t now = NowMs();
	if (now - m_sessionAt > 500) {
		m_session = Take(mb_shim_session_id(m_shim));
		m_sessionAt = now;
	}
	return m_session;
}

std::optional<json> Shim::PollCommand()
{
	if (!m_shim) return std::nullopt;
	char* s = mb_shim_poll_command(m_shim);
	if (!s) return std::nullopt;
	std::string text = Take(s);
	try {
		return json::parse(text);
	} catch (const std::exception& e) {
		log::Error("comando com JSON inválido ({}): {}", e.what(), text.substr(0, 200));
		return json::object();
	}
}

void Shim::SendResult(const json& result)
{
	if (m_shim) mb_shim_send_result(m_shim, result.dump(-1, ' ', false, json::error_handler_t::replace).c_str());
}

void Shim::SendSnapshot(const json& snapshot)
{
	if (m_shim) mb_shim_send_snapshot(m_shim, snapshot.dump(-1, ' ', false, json::error_handler_t::replace).c_str());
}

void Shim::StateUnchanged(int64_t capturedUs)
{
	if (m_shim) mb_shim_state_unchanged(m_shim, capturedUs);
}

void Shim::EmitEvent(const json& event)
{
	if (m_shim) mb_shim_emit_event(m_shim, event.dump(-1, ' ', false, json::error_handler_t::replace).c_str());
}

std::optional<json> Shim::PollCoopPoses()
{
	if (!m_shim) return std::nullopt;
	char* s = mb_shim_poll_coop_poses(m_shim);
	if (!s) return std::nullopt;
	std::string text = Take(s);
	return json::parse(text, nullptr, false);   // inválido = não é objeto; quem lê descarta
}

void Shim::SendCoopPoses(const json& frame)
{
	if (m_shim) mb_shim_send_coop_poses(m_shim, frame.dump(-1, ' ', false, json::error_handler_t::replace).c_str());
}

bool Shim::TakeResync() { return m_shim && mb_shim_take_resync(m_shim) != 0; }

void Shim::SetCapabilities(const json& caps, const std::string& reason)
{
	if (m_shim) mb_shim_set_capabilities(m_shim, caps.dump().c_str(), reason.c_str());
}

void Shim::SetHelloExtra(const json& extra)
{
	if (m_shim) mb_shim_set_hello_extra(m_shim, extra.dump().c_str());
}

}  // namespace mb
