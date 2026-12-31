// Shim.h — invólucro fino da API C do mb-shim (bridge/crates/mb-shim/include/mb_shim.h). Só da thread principal.
#pragma once

#include "Common.h"
#include "mb_shim.h"

namespace mb {

class Shim {
public:
	~Shim() { Destroy(); }

	bool Create(const json& config);
	void Destroy();
	bool Valid() const { return m_shim != nullptr; }
	MbShim* Raw() const { return m_shim; }

	int State() const { return m_shim ? mb_shim_state(m_shim) : MB_STATE_DISCONNECTED; }
	bool Connected() const { return State() == MB_STATE_CONNECTED; }
	std::string SessionId() const;

	std::optional<json> PollCommand();
	void SendResult(const json& result);
	void SendSnapshot(const json& snapshot);
	void StateUnchanged(int64_t capturedUs);     // nada mudou desde o último snapshot
	void EmitEvent(const json& event);
	bool TakeResync();
	std::optional<json> PollCoopPoses();          // CoopPoseFrame de outro computador
	void SendCoopPoses(const json& frame);
	void SetCapabilities(const json& caps, const std::string& reason);
	void SetHelloExtra(const json& extra);

private:
	MbShim* m_shim = nullptr;
	mutable std::string m_session;
	mutable int64_t m_sessionAt = 0;
};

}  // namespace mb
