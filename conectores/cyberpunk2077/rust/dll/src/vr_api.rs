//! O VR do jogo na API `vr.*`: o que o [`mb_vr_api`] precisa saber dele.

use std::sync::Arc;

use mb_cyberpunk_hands::rules;
use mb_cyberpunk_rtti::session::VrSource;
use mb_shim::v1::{Capability, VrFrame, VrHapticsRequest};
use mb_shim::vr_rules;
use mb_vr_rules::{Fired, Rules, Slot};

use crate::VR;

pub struct Source;

impl VrSource for Source {
    fn frame(&self) -> VrFrame {
        let holding = mb_cyberpunk_hands::holding();
        mb_vr_api::frame(VR.get(), holding, &mb_cyberpunk_hands::axes())
    }

    fn haptics(&self, request: &VrHapticsRequest) -> Result<(), String> {
        mb_vr_api::haptics(VR.get(), request)
    }

    fn rules(&self) -> Option<Capability> {
        Some(vr_rules::capability(&rules::ACTIONS, &rules::GESTURES))
    }

    fn follow_rules(&self, slot: Option<Arc<Slot>>) {
        rules::follow(slot);
    }

    fn take_fired(&self, each: &mut dyn FnMut(&Rules, Fired)) {
        rules::take(each);
    }
}
