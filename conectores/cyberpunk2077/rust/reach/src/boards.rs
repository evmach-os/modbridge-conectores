//! O que o jogo está mostrando agora: respostas de um diálogo e telefone tocando. Lido dos quadros (*blackboards*) dele.

use mb_cyberpunk_call::{Arg, Held, Inside};
use mb_cyberpunk_rtti::names::cname;

use crate::pick::Offers;
use crate::talk::Choices;

/// Um quadro do jogo.
struct Board<'a> {
    inside: &'a Inside,
    /// Os nomes dos campos.
    fields: Held,
    values: Held,
}

impl<'a> Board<'a> {
    /// `None` = o jogo ainda não o criou.
    fn open(inside: &'a Inside, name: &str) -> Result<Option<Self>, String> {
        Self::of(inside, name, None)
    }

    /// O quadro geral, ou o que é só de `whose`.
    fn of(inside: &'a Inside, name: &str, whose: Option<u64>) -> Result<Option<Self>, String> {
        const MISSING: &str = "sem os quadros do jogo";
        let all = inside.call_global("GetAllBlackboardDefs", &[])?.value()?;
        let fields = inside.get(all.object().ok_or(MISSING)?, name)?;
        let system = inside.call_static("ScriptGameInstance", "GetBlackboardSystem", &[])?;
        let system = system.value()?;
        let system = system.object().ok_or(MISSING)?;
        let values = match whose {
            None => inside.call(system, "Get", &[Arg::Held(&fields)])?,
            Some(whose) => {
                let id = inside.call(whose, "GetEntityID", &[])?.value()?;
                inside.call(
                    system,
                    "GetLocalInstanced",
                    &[Arg::Held(&id), Arg::Held(&fields)],
                )?
            }
        };
        let values = values.value()?;
        let there = fields.object().is_some() && values.object().is_some();
        Ok(there.then_some(Self {
            inside,
            fields,
            values,
        }))
    }

    fn read(&self, how: &str, name: &str) -> Result<Held, String> {
        let gone = || "o quadro do jogo sumiu".to_string();
        let fields = self.fields.object().ok_or_else(gone)?;
        let id = self.inside.get(fields, name)?;
        let values = self.values.object().ok_or_else(gone)?;
        self.inside.call(values, how, &[Arg::Held(&id)])?.value()
    }

    fn int(&self, name: &str) -> Result<i64, String> {
        Ok(self.read("GetInt", name)?.int())
    }

    /// `None` = vazio.
    fn variant(&self, name: &str) -> Result<Option<Held>, String> {
        Ok(self.read("GetVariant", name)?.inside())
    }
}

/// As respostas na tela.
pub fn choices(inside: &Inside) -> Result<Option<Choices>, String> {
    let Some(board) = Board::open(inside, "UIInteractions")? else {
        return Ok(None);
    };
    let Some(hubs) = board.variant("DialogChoiceHubs")? else {
        return Ok(None);
    };
    let active = board.int("ActiveChoiceHubID")?;
    for hub in inside.field(&hubs, "choiceHubs")?.items() {
        let id = inside.field(&hub, "id")?.int();
        if id == active {
            return Ok(Some(Choices {
                id: id as i32,
                count: inside.field(&hub, "choices")?.items().len(),
                selected: usize::try_from(board.int("SelectedIndex")?).unwrap_or(0),
            }));
        }
    }
    Ok(None)
}

/// O que o jogo oferece em quem o jogador olha: a ação de uma coisa, ou o que há dentro dela.
pub fn offers(inside: &Inside) -> Result<Offers, String> {
    let mut out = Offers::default();
    let Some(board) = Board::open(inside, "UIInteractions")? else {
        return Ok(out);
    };
    for (name, active) in [("InteractionChoiceHub", "active"), ("LootData", "isActive")] {
        let Some(hub) = board.variant(name)? else {
            continue;
        };
        if !inside.field(&hub, active)?.is_true() {
            continue;
        }
        for choice in &inside.field(&hub, "choices")?.items() {
            let hold = inside.field(choice, "isHoldAction")?.is_true();
            let action = inside.field(choice, "inputAction")?.id();
            let is = |names: [&str; 3]| names.iter().any(|n| action == cname(n));
            if is(["Choice2", "Choice2_Hold", "PickUpBody"]) {
                // Num corpo há as duas no mesmo botão: equipar o que ele tem, ou segurar e carregá-lo. A de segurar ganha.
                out.second = Some(hold || out.second == Some(true));
            } else if is(["Choice1", "Choice1_Hold", "UI_Apply"]) {
                out.first = out.first.or(Some(hold));
            }
        }
    }
    Ok(out)
}

/// O jogador leva um corpo no ombro?
pub fn carrying(inside: &Inside, player: u64) -> Result<bool, String> {
    let Some(board) = Board::of(inside, "PlayerStateMachine", Some(player))? else {
        return Ok(false);
    };
    // `gamePSMBodyCarrying.Carry`
    Ok(board.int("BodyCarrying")? == 2)
}

/// Alguém está ligando para o jogador?
pub fn ringing(inside: &Inside) -> Result<bool, String> {
    let Some(board) = Board::open(inside, "UI_ComDevice")? else {
        return Ok(false);
    };
    let Some(call) = board.variant("PhoneCallInformation")? else {
        return Ok(false);
    };
    // `questPhoneCallPhase.IncomingCall`
    Ok(inside.field(&call, "callPhase")?.int() == 1)
}

/// Atende ou recusa quem está ligando. É o pedido que o próprio jogo faz.
pub fn answer(inside: &Inside, refuse: bool) -> Result<(), String> {
    const MISSING: &str = "sem o telefone do jogo";
    let board = Board::open(inside, "UI_ComDevice")?.ok_or(MISSING)?;
    let call = board.variant("PhoneCallInformation")?.ok_or(MISSING)?;
    let request = inside.create("PickupPhoneRequest")?;
    let object = request.object().ok_or(MISSING)?;
    inside.set(object, "CallInformation", &Arg::Held(&call))?;
    inside.set(object, "shouldBeRejected", &Arg::Bool(refuse))?;
    let systems = inside.call_static("ScriptGameInstance", "GetScriptableSystemsContainer", &[])?;
    let systems = systems.value()?;
    let name = [Arg::Id(cname("PhoneSystem"))];
    let phone = inside.call(systems.object().ok_or(MISSING)?, "Get", &name)?;
    let phone = phone.value()?;
    inside.call(
        phone.object().ok_or(MISSING)?,
        "QueueRequest",
        &[Arg::Held(&request)],
    )?;
    Ok(())
}
