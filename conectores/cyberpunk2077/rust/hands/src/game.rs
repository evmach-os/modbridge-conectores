//! O que os movimentos precisam do jogo além dos botões: saber a arma na mão e as do coldre, e pedir a troca delas. Roda na
//! thread do jogo, pelas funções dele; as regras (sem arma numa conversa, por exemplo) continuam sendo dele.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::*};
use std::sync::{Mutex, Once, PoisonError};
use std::time::{Duration, Instant};

use mb_cyberpunk_call::{Arg, Held, Inside, every_frame};
use mb_cyberpunk_rtti::names::tweak_id;
use mb_vr::hands::{HANDS, WORLD};
use mb_vr::math::{Pose, Quat, Vec3};

use crate::act::{self, Spot};
use crate::body::Place;
use crate::holster::Piece;
use crate::moves::{Action, Item};
use crate::pad::button;
use crate::places::{self, Places};
use crate::stowed::{self, From, Stowed, Want};
use crate::weapons::{self, FISTS, Way};
use crate::wheel::Wheel;
use crate::worn::Kind;
use mb_vr_hands::ready::{Gun, Ready, Step};
use mb_vr_hands::reload::{self, Layout, Load};
use mb_vr_hands::threat::{NEAR, Notice, Threat, raised};

/// `gamedataItemType`.
const FIRST_WEAPON: i64 = 76;
/// `EquipmentManipulationAction`.
const LAST_WEAPON: i64 = 7;
const ARMS: i64 = 1;
const LAUNCHER: i64 = 21;
const UNEQUIP: i64 = 22;
const SLOT_1: i64 = 28;
/// `gamedataEquipmentArea.Weapon`.
const WEAPONS: i64 = 41;

/// Quanto um giro pedido no ar espera.
const LANDS: Duration = Duration::from_secs(1);
const LOOK_EVERY: Duration = Duration::from_millis(100);
const PEOPLE_EVERY: Duration = Duration::from_millis(250);
const SLOTS_EVERY: Duration = Duration::from_secs(1);

static ENABLED: AtomicBool = AtomicBool::new(false);
static REQUESTS: AtomicU32 = AtomicU32::new(0);
static TURNS: AtomicU32 = AtomicU32::new(0);
static THREATS: AtomicU32 = AtomicU32::new(0);
static KEPT: AtomicU32 = AtomicU32::new(0);
static RAISED: AtomicU32 = AtomicU32::new(0);
static WHEELS: AtomicU32 = AtomicU32::new(0);
/// Recargas pelas mãos, e as que o botão do jogo teve de terminar.
static FILLED: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];
static ERRORS: AtomicU32 = AtomicU32::new(0);
/// O que há nos espaços de arma, para o log.
static SLOTS: Mutex<Slots> = Mutex::new([None; 3]);
static ERROR: Mutex<String> = Mutex::new(String::new());

pub fn turn_on() -> Result<(), String> {
    static ONCE: Once = Once::new();
    mb_cyberpunk_call::turn_on().map_err(|e| format!("coldres e golpes: {e}"))?;
    ONCE.call_once(|| {
        let mut state = Watch::default();
        every_frame(move |inside| state.frame(inside));
    });
    ENABLED.store(true, SeqCst);
    Ok(())
}

pub fn turn_off() {
    ENABLED.store(false, SeqCst);
    act::set_item(Item::Unknown);
    act::set_spot(Spot::Unknown);
    act::set_looking(false);
    act::take_turns();
    act::set_gun(None);
    act::set_by_parts(false);
}

pub fn summary() -> String {
    let error = ERROR.lock().unwrap_or_else(PoisonError::into_inner);
    format!(
        "esquema de controle {:?}, coldres: {:?}, na mão {:?}, armas {:?}, {} pedidos, {} giros, {} ameaças, {} vezes mantida pronta e {} erguida, {} solturas da roda, {} recargas pelas mãos ({} com o botão), {}, {} erros{}{error}",
        act::scheme(),
        act::spot(),
        act::item(),
        *SLOTS.lock().unwrap_or_else(PoisonError::into_inner),
        REQUESTS.load(Relaxed),
        TURNS.load(Relaxed),
        THREATS.load(Relaxed),
        KEPT.load(Relaxed),
        RAISED.load(Relaxed),
        WHEELS.load(Relaxed),
        FILLED[0].load(Relaxed),
        FILLED[1].load(Relaxed),
        stowed::summary(),
        ERRORS.load(Relaxed),
        if error.is_empty() { "" } else { ": " }
    )
}

#[derive(Default)]
struct Watch {
    looked: Option<Instant>,
    listed: Option<Instant>,
    slots: Slots,
    models: Models,
    threat: Threat,
    people: Vec<(u64, Vec3)>,
    counted: Option<Instant>,
    ready: Ready,
    /// O giro pedido e ainda não feito.
    turning: Option<(Instant, i32)>,
    wheel: Wheel,
    /// O estado de tiro que havia antes de segurarmos a recarga do jogo.
    held: Option<i64>,
    /// A recarga pedida: quando, e a arma como estava.
    filling: Option<(Instant, reload::Gun)>,
    places: Places,
    stowed: Stowed,
}

impl Watch {
    fn frame(&mut self, inside: &Inside) {
        if !ENABLED.load(Acquire) || HANDS.read().is_none() {
            // Sem nós, quem decide quando a arma baixa é o jogo.
            if self.ready.stop()
                && let Some(player) = inside.player()
            {
                note(force_ready(inside, player, false));
            }
            if self.held.is_some()
                && let Some(player) = inside.player()
            {
                note(self.hold_reload(inside, player, false));
            }
            self.undress(inside);
            return;
        }
        let now = Instant::now();
        let due = |last: Option<Instant>, every| last.is_none_or(|t| now - t >= every);
        let Some(player) = inside.player() else {
            // Outra partida: o jogador novo começa sem o que pedimos ao antigo.
            self.ready.stop();
            self.turning = None;
            (self.held, self.filling) = (None, None);
            self.stowed.forget();
            act::set_seen(Default::default());
            act::set_gun(None);
            act::set_item(Item::Unknown);
            act::set_spot(Spot::Unknown);
            act::set_looking(false);
            return;
        };
        let looks = due(self.looked, LOOK_EVERY);
        if looks {
            self.looked = Some(now);
            let (item, gun) = note(in_hand(inside, player, &mut self.models)).unwrap_or_default();
            act::set_item(item);
            act::set_gun(gun);
            let held = gun.map(|(gun, _)| gun);
            let (spot, busy, scene, state) = note(spot(inside, player)).unwrap_or_default();
            act::set_spot(spot);
            act::set_busy(busy);
            let seat = spot
                .in_vehicle()
                .then(|| note(seat(inside, player)).flatten());
            act::set_seat(seat.flatten());
            act::set_looking(spot.in_vehicle() && !scene);
            let empty = held.is_some_and(|gun| gun.rounds == Some(0));
            let hold = empty && spot == Spot::OnFoot && act::holds_reload();
            note(self.hold_reload(inside, player, hold));
            if let Some((asked, before)) = self.filling
                && now - asked >= FILLS
            {
                self.filling = None;
                // O carregador não encheu: o botão do jogo termina.
                if held.is_some_and(|gun| gun.id == before.id && gun.rounds == before.rounds) {
                    act::allow_reload();
                    act::tap(button::X);
                    FILLED[1].fetch_add(1, Relaxed);
                }
            }
            let state = if act::item() == Item::Gun && !scene {
                state
            } else {
                0
            };
            // Num veículo o gatilho acelera.
            let on_trigger = spot == Spot::OnFoot && !busy && on_trigger();
            match self.ready.step(now, state_of(state), on_trigger) {
                Some(Step::Keep) if note(keep_ready(inside, player)).is_some() => {
                    KEPT.fetch_add(1, Relaxed);
                }
                Some(Step::Raise) if note(force_ready(inside, player, true)).is_some() => {
                    RAISED.fetch_add(1, Relaxed);
                }
                Some(Step::Settle) => {
                    // A hora nova vai antes, senão o jogo a baixa de novo.
                    if act::item() == Item::Gun {
                        note(keep_ready(inside, player));
                    }
                    note(force_ready(inside, player, false));
                }
                _ => {}
            }
        }
        let shows = stowed::shows().filter(|_| act::dressed());
        if shows.is_none() {
            self.undress(inside);
        } else {
            if looks {
                let hands = [HOLDER, OTHER_HOLDER]
                    .map(|s| note(in_slot(inside, player, s)).unwrap_or_default());
                note(self.stowed.hide(inside, hands));
            }
            let left = act::fit().left_handed;
            act::set_seen(note(self.stowed.place(inside, player, left)).unwrap_or_default());
        }
        let open = || note(wheel_open(inside)).unwrap_or_default();
        let [held, pointing] = act::wheel();
        if let Some(button) = self.wheel.step(now, held, pointing, open) {
            act::tap(button);
            WHEELS.fetch_add(1, Relaxed);
        }
        if act::item() != Item::Gun {
            self.people.clear();
        } else if due(self.counted, PEOPLE_EVERY) {
            self.counted = Some(now);
            self.people = note(civilians(inside, player)).unwrap_or_default();
        }
        if let Some(notice) = self.threat.step(now, gun(), &self.people) {
            note(tell(inside, player, notice));
        }
        if due(self.listed, SLOTS_EVERY) || places::waiting() {
            self.listed = Some(now);
            if let Some(index) = note(scheme(inside)) {
                act::set_scheme(index);
            }
            if let Some(carried) = note(slots(inside, player)) {
                self.slots = carried.each_ref().map(|c| c.as_ref().map(|c| c.piece));
                *SLOTS.lock().unwrap_or_else(PoisonError::into_inner) = self.slots;
                let keys = carried
                    .each_ref()
                    .map(|c| c.as_ref().map(|c| (c.piece, c.key)));
                let hand = note(in_slot(inside, player, HOLDER)).filter(|key| *key != 0);
                note(self.places.see(keys, hand));
                let mut wants = weapons_worn(carried, self.places.at);
                wants.extend(note(others_worn(inside, player)).unwrap_or_default());
                act::set_stock(wants.iter().map(|w| w.place));
                if let Some(shows) = shows {
                    note(self.stowed.dress(shows, inside, player, wants));
                }
            }
        }
        let turns = act::take_turns();
        if turns != 0 {
            self.turning = Some((now, turns));
        }
        if let Some((asked, turns)) = self.turning {
            let done = note(turn(inside, player, turns as f32 * act::turn_step()));
            // No ar, o giro espera os pés no chão: um só, o último pedido.
            self.turning = match done {
                Some(false) if now - asked < LANDS => Some((asked, turns.signum())),
                _ => None,
            };
        }
        if let Some(action) = act::take() {
            REQUESTS.fetch_add(1, Relaxed);
            if let Action::Load(load) = action {
                let before = note(self.load(inside, player, load)).flatten();
                self.filling = before.map(|gun| (now, gun));
                return;
            }
            note(match self.request(action) {
                Some(what) => ask(inside, player, what),
                None => drop_weapon(inside, player),
            });
        }
    }

    fn undress(&mut self, inside: &Inside) {
        act::set_seen(Default::default());
        note(self.stowed.clear(inside));
    }

    /// O número do pedido ao sistema de equipamento. `None` = largar, que é outra ação.
    fn request(&self, action: Action) -> Option<i64> {
        Some(match action {
            Action::Draw(place) => {
                let at = self.places.at.iter().position(|p| *p == Some(place));
                // Coldre vazio: a última arma usada.
                at.map_or(LAST_WEAPON, |slot| SLOT_1 + slot as i64)
            }
            Action::DrawLast => LAST_WEAPON,
            Action::Holster => UNEQUIP,
            Action::Arms => ARMS,
            Action::Launcher => LAUNCHER,
            Action::Drop | Action::Load(_) => return None,
        })
    }

    /// Põe na arma o que a mão trouxe. Devolve a arma como estava, se o botão do jogo tiver de terminar caso nada mude.
    fn load(
        &mut self,
        inside: &Inside,
        player: u64,
        load: Load,
    ) -> Result<Option<reload::Gun>, String> {
        let weapon = right_hand(inside, player)?;
        let Some(object) = weapon.object() else {
            return Ok(None);
        };
        let id = inside.call(object, "GetItemID", &[])?.value()?;
        let way = model(inside, object, &id, &mut self.models)?.way;
        let (gun, layout) = magazine(inside, object, &id, &way)?;
        let (now, room) = (gun.rounds.unwrap_or(0), layout.room.unwrap_or(0));
        let fits = room.saturating_sub(now).min(layout.spares.unwrap_or(0));
        if fits == 0 {
            return Ok(None);
        }
        FILLED[0].fetch_add(1, Relaxed);
        if let Load::Rounds(n) = load {
            put(inside, object, now + n.min(fits))?;
            return Ok(None);
        }
        note(fill(inside, object));
        Ok(Some(gun))
    }

    /// Com o carregador vazio o jogo recarrega sozinho depois de 0,3 s (`NoAmmoDecisions.ToReload`), menos num estado de tiro
    /// em que as duas armas atiram juntas. Enquanto as mãos cuidam da recarga, o quadro diz esse estado.
    fn hold_reload(&mut self, inside: &Inside, player: u64, on: bool) -> Result<(), String> {
        if !on && self.held.is_none() {
            return Ok(());
        }
        let (fields, state) = player_state(inside, player)?;
        const MISSING: &str = "sem os quadros do jogo";
        let id = inside.get(fields.object().ok_or(MISSING)?, "ShootState")?;
        let state = state.object().ok_or(MISSING)?;
        let now = inside.call(state, "GetInt", &[Arg::Held(&id)])?;
        let write = match (now.value()?.int(), on) {
            // Estado do jogo, ou o nosso que continua.
            (BOTH_SHOOT..=6, true) => return Ok(()),
            (now, true) => {
                self.held = Some(now);
                BOTH_SHOOT
            }
            (now, false) => match self.held.take() {
                Some(before) if now == BOTH_SHOOT => before,
                _ => return Ok(()),
            },
        };
        inside.call(state, "SetInt", &[Arg::Held(&id), Arg::Int(write)])?;
        Ok(())
    }
}

/// Onde o jogador está, e se o jogo comanda as mãos dele, pelos quadros (*blackboards*) do jogo.
/// O lugar, se o jogo comanda as mãos, se é uma cena, e o estado da arma.
fn spot(inside: &Inside, player: u64) -> Result<(Spot, bool, bool, i64), String> {
    const MISSING: &str = "sem os quadros do jogo";
    let all = inside.call_global("GetAllBlackboardDefs", &[])?.value()?;
    let all = all.object().ok_or(MISSING)?;
    let boards = inside.system("gameBlackboardSystem")?;
    let read = |board: &Held, fields: &Held, how: &str, name: &str| {
        let id = inside.get(fields.object().ok_or(MISSING)?, name)?;
        let board = board.object().ok_or(MISSING)?;
        inside.call(board, how, &[Arg::Held(&id)])?.value()
    };
    let fields = inside.get(all, "UI_System")?;
    let ui = inside.call(boards, "Get", &[Arg::Held(&fields)])?.value()?;
    if read(&ui, &fields, "GetBool", "IsInMenu")?.is_true() {
        act::set_dressed(false);
        return Ok((Spot::Menu, true, false, 0));
    }
    let fields = inside.get(all, "PlayerStateMachine")?;
    let id = inside.call(player, "GetEntityID", &[])?.value()?;
    let whose = [Arg::Held(&id), Arg::Held(&fields)];
    let state = inside.call(boards, "GetLocalInstanced", &whose)?.value()?;
    let number = |name: &str| Ok::<_, String>(read(&state, &fields, "GetInt", name)?.int());
    let gun = number("RightWeapon")?;
    let vehicle = number("Vehicle")?;
    let carrying = number("BodyCarrying")?;
    let scene = vehicle == VEHICLE_SCENE || number("SceneTier")? > 2;
    // No ar, numa escada ou nadando, as pernas são da animação.
    let walks = number("LocomotionDetailed")?;
    let swims = number("Swimming")? != 0;
    act::set_grounded(!scene && WALKING.contains(&walks) && !swims);
    let mut busy = scene || carrying > 0 || vehicle == VEHICLE_CHANGES;
    for (name, theirs) in HANDS_TAKEN {
        busy = busy || theirs(number(name)?);
    }
    let spot = match vehicle {
        1 => Spot::Driving,
        6 => Spot::DriverCombat,
        _ => {
            let vehicle = inside.call(player, "GetMountedVehicle", &[])?.value()?;
            match (vehicle.object(), carrying) {
                (Some(_), _) => Spot::Riding,
                // Carregando, ou mirando o arremesso.
                (None, 2 | 5) => Spot::Carrying,
                _ => Spot::OnFoot,
            }
        }
    };
    // Num menu, num veículo, numa cena e na água o corpo fica como o do jogo.
    act::set_dressed(!scene && !swims && matches!(spot, Spot::OnFoot | Spot::Carrying));
    Ok((spot, busy, scene, gun))
}

/// `PlayerStateMachine.ShootState`: o primeiro dos três em que o jogo não recarrega.
const BOTH_SHOOT: i64 = 4;
/// Quanto esperar as balas de [`fill`].
const FILLS: Duration = Duration::from_millis(500);

/// Os campos do quadro `PlayerStateMachine`, e o do jogador.
fn player_state(inside: &Inside, player: u64) -> Result<(Held, Held), String> {
    let all = inside.call_global("GetAllBlackboardDefs", &[])?.value()?;
    let all = all.object().ok_or("sem os quadros do jogo")?;
    let fields = inside.get(all, "PlayerStateMachine")?;
    let boards = inside.system("gameBlackboardSystem")?;
    let id = inside.call(player, "GetEntityID", &[])?.value()?;
    let whose = [Arg::Held(&id), Arg::Held(&fields)];
    let state = inside.call(boards, "GetLocalInstanced", &whose)?.value()?;
    Ok((fields, state))
}

/// Onde o jogo prende o que V tem nas mãos: a direita e a esquerda.
const HOLDER: &str = "AttachmentSlots.WeaponRight";
const OTHER_HOLDER: &str = "AttachmentSlots.WeaponLeft";

/// O que há na mão direita de V.
fn right_hand(inside: &Inside, player: u64) -> Result<Held, String> {
    held_in(inside, player, HOLDER)
}

/// O número do que está ali. 0 = nada.
fn in_slot(inside: &Inside, player: u64, slot: &str) -> Result<u64, String> {
    match held_in(inside, player, slot)?.object() {
        Some(object) => {
            let id = inside.call(object, "GetItemID", &[])?.value()?;
            item_key(inside, &id)
        }
        None => Ok(0),
    }
}

fn held_in(inside: &Inside, player: u64, slot: &str) -> Result<Held, String> {
    let items = inside.system("gameTransactionSystem")?;
    let slot = Arg::Id(tweak_id(slot));
    let held = inside.call(items, "GetItemInSlot", &[Arg::Object(player), slot])?;
    held.value()
}

/// A arma, com as balas dela e o mecanismo. `item` é o número dela no inventário: duas iguais têm sementes diferentes.
fn magazine(
    inside: &Inside,
    weapon: u64,
    item: &Held,
    way: &Way,
) -> Result<(reload::Gun, Layout), String> {
    const MISSING: &str = "arma sem o quadro de munição";
    let all = inside.call_global("GetAllBlackboardDefs", &[])?.value()?;
    let fields = inside.get(all.object().ok_or(MISSING)?, "Weapon")?;
    let fields = fields.object().ok_or(MISSING)?;
    let board = inside.call(weapon, "GetSharedData", &[])?.value()?;
    let board = board.object().ok_or(MISSING)?;
    let read = |name: &str| -> Result<i64, String> {
        let id = inside.get(fields, name)?;
        let value = inside.call(board, "GetUint", &[Arg::Held(&id)])?.value()?;
        Ok(value.int())
    };
    let (rounds, room) = (read("MagazineAmmoCount")?, read("MagazineAmmoCapacity")?);
    let all = inside.call(weapon, "GetTotalAmmoCount", &[])?.value()?;
    let gun = reload::Gun {
        id: item_key(inside, item)?,
        kind: way.kind,
        rounds: u32::try_from(rounds).ok(),
        spare: all.int() > rounds,
    };
    let room = u32::try_from(room).unwrap_or(0);
    let layout = Layout {
        mechanism: way.how,
        points: way.points,
        room: Some(room),
        // O total do jogo conta as que estão na arma.
        spares: u32::try_from(all.int() - rounds).ok(),
        each: if way.whole { room } else { 1 },
    };
    Ok((gun, layout))
}

/// O número de um item no inventário (`ItemID`).
fn item_key(inside: &Inside, item: &Held) -> Result<u64, String> {
    let seed = inside.field(item, "rngSeed")?.int() as u64;
    Ok(gun_id(inside.field(item, "id")?.id(), seed))
}

/// Nunca 0, que é "nenhuma arma".
fn gun_id(record: u64, seed: u64) -> u64 {
    (record.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ seed).max(1)
}

/// O carregador inteiro: começar e terminar a recarga na mesma hora, sem a animação, como o jogo faz ao guardar uma arma com o
/// recarregador automático (`HandleWeaponUnequip`).
fn fill(inside: &Inside, weapon: u64) -> Result<(), String> {
    inside.call(weapon, "StartReload", &[])?;
    inside.call(weapon, "StopReload", &[])?;
    Ok(())
}

/// Só algumas balas, pelo aviso com que as vantagens do jogo as devolvem. A reserva é o total menos as da arma: nada é criado.
fn put(inside: &Inside, weapon: u64, rounds: u32) -> Result<(), String> {
    let record = inside.call(weapon, "GetWeaponRecord", &[])?.value()?;
    let record = record.object().ok_or("arma sem registro")?;
    let ammo = inside.call(record, "Ammo", &[])?.value()?;
    let ammo = ammo.object().ok_or("arma sem munição")?;
    let ammo = inside.call(ammo, "GetID", &[])?.value()?;
    let ammo = inside.call_static("gameItemID", "CreateQuery", &[Arg::Held(&ammo)])?;
    let event = inside.create("gameweaponeventsSetAmmoCountEvent")?;
    let object = event.object().ok_or("sem o aviso de balas")?;
    inside.set(object, "ammoTypeID", &Arg::Held(&ammo.value()?))?;
    inside.set(object, "count", &Arg::Int(rounds.into()))?;
    inside.call(weapon, "QueueEvent", &[Arg::Held(&event)])?;
    Ok(())
}

/// O dedo da mão da arma está no gatilho.
fn on_trigger() -> bool {
    let hand = usize::from(!act::fit().left_handed);
    HANDS.read().is_some_and(|input| {
        let hand = input.hands[hand];
        hand.touch.trigger || hand.trigger > 0.0
    })
}

/// `gamePSMRangedWeaponStates`.
fn state_of(gun: i64) -> Gun {
    match gun {
        5 => Gun::Ready,
        6 => Gun::Lowered,
        _ => Gun::Other,
    }
}

/// O jogo guarda a hora em que a arma ficou pronta e a baixa quando essa hora fica velha. Aqui ela vira a de agora, como quando
/// alguém atira. Se a arma sobe, e onde pode, quem decide é o jogo.
fn keep_ready(inside: &Inside, player: u64) -> Result<(), String> {
    let time = inside.system("gameTimeSystem")?;
    let now = inside.call(time, "GetSimTime", &[])?.value()?;
    let now = inside.call_static("EngineTime", "ToFloat", &[Arg::Held(&now)])?;
    let now = now.value()?.float();
    let event = inside.create("gamestateMachineeventPostponedParameterFloat")?;
    let object = event.object().ok_or("sem o aviso de arma pronta")?;
    inside.set(object, "id", &Arg::Text("RightTurnOffPublicSafeTimeStamp"))?;
    inside.set(object, "value", &Arg::Float(now))?;
    inside.set(object, "aspect", &Arg::Text("Permanent"))?;
    inside.call(player, "QueueEvent", &[Arg::Held(&event)])?;
    Ok(())
}

/// Levanta a arma baixada sem tocar no gatilho: é o parâmetro com que o próprio jogo a obriga a ficar pronta (`ShouldLeaveSafe`).
/// Ele fica ligado até alguém o desligar.
fn force_ready(inside: &Inside, player: u64, on: bool) -> Result<(), String> {
    let event = inside.create("gamestateMachineeventPostponedParameterBool")?;
    let object = event.object().ok_or("sem o pedido de arma pronta")?;
    inside.set(object, "id", &Arg::Text("ForceReadyState"))?;
    inside.set(object, "value", &Arg::Bool(on))?;
    inside.set(object, "aspect", &Arg::Text("Permanent"))?;
    inside.call(player, "QueueEvent", &[Arg::Held(&event)])?;
    Ok(())
}

/// A posição do esquema de controle escolhido na lista da opção do jogo.
fn scheme(inside: &Inside) -> Result<i64, String> {
    const MISSING: &str = "sem as opções do jogo";
    let settings = inside.call_static("ScriptGameInstance", "GetSettingsSystem", &[])?;
    let settings = settings.value()?;
    let name = [
        Arg::Text("/controls/controller"),
        Arg::Text("InputSchemesMode"),
    ];
    let option = inside
        .call(settings.object().ok_or(MISSING)?, "GetVar", &name)?
        .value()?;
    let index = inside.call(option.object().ok_or(MISSING)?, "GetIndex", &[])?;
    Ok(index.value()?.int())
}

fn wheel_open(inside: &Inside) -> Result<bool, String> {
    const MISSING: &str = "sem os quadros do jogo";
    let all = inside.call_global("GetAllBlackboardDefs", &[])?.value()?;
    let fields = inside.get(all.object().ok_or(MISSING)?, "UI_QuickSlotsData")?;
    let boards = inside.system("gameBlackboardSystem")?;
    let board = inside.call(boards, "Get", &[Arg::Held(&fields)])?.value()?;
    let id = inside.get(fields.object().ok_or(MISSING)?, "UIRadialContextRequest")?;
    let board = board.object().ok_or(MISSING)?;
    let open = inside.call(board, "GetBool", &[Arg::Held(&id)])?.value()?;
    Ok(open.is_true())
}

/// O corpo num veículo, a partir da câmera do jogo. Ele olha para a frente do veículo, com a inclinação dele.
fn seat(inside: &Inside, player: u64) -> Result<Option<Quat>, String> {
    let body = inside.call(player, "GetWorldOrientation", &[])?.value()?;
    let [x, y, z, w] = body.floats()[..] else {
        return Err("o jogador não tem direção".into());
    };
    let length = x * x + y * y + z * z + w * w;
    let view = WORLD.read().filter(|_| (0.9..1.1).contains(&length));
    Ok(view.map(|v| (v.aim.conjugate() * Quat::new(x, y, z, w)).normalized()))
}

/// `gamePSMVehicle`: entrando ou saindo, e numa cena.
const VEHICLE_CHANGES: i64 = 4;
const VEHICLE_SCENE: i64 = 7;
/// Um campo do quadro, e os valores dele em que as mãos não são do usuário.
type Taken = (&'static str, fn(i64) -> bool);
/// Os estados em que as mãos são da animação do jogo. Os números são os das listas dele (`gamePSM…`).
const HANDS_TAKEN: [Taken; 7] = [
    ("RightWeapon", |n| n == 2), // recarga
    // 2 é a troca de implante: os braços continuam com os controles.
    ("UpperBody", |n| n == 3), // recarga
    ("Consumable", |n| n > 0),
    ("CombatGadget", |n| n > 0),
    ("LocomotionDetailed", |n| matches!(n, 8..=13 | 29 | 31)), // subir, pular muro, escada, caído
    ("Swimming", |n| n > 0),
    ("Takedown", |n| n > 0),
];

/// `gamePSMDetailedLocomotionStates` com os pés no chão: parado, andando mirando, agachado, correndo, pousando e correndo agachado.
const ON_THE_GROUND: [i64; 6] = [1, 2, 3, 4, 23, 30];

/// E os que andam, para as pernas: tudo o que está em [`ON_THE_GROUND`], menos correr agachado e pousar, que têm animação própria.
const WALKING: [i64; 4] = [1, 2, 3, 4];

/// O giro é um teletransporte para o mesmo lugar, que zera a velocidade: no ar V perderia o impulso, e num elevador andando o
/// lugar lido já passou. Ali não giramos.
fn may_turn(inside: &Inside, player: u64) -> Result<bool, String> {
    const MISSING: &str = "sem os quadros do jogo";
    let (fields, state) = player_state(inside, player)?;
    let read = |how: &str, name: &str| {
        let id = inside.get(fields.object().ok_or(MISSING)?, name)?;
        let state = state.object().ok_or(MISSING)?;
        inside.call(state, how, &[Arg::Held(&id)])?.value()
    };
    let steps = read("GetInt", "LocomotionDetailed")?.int();
    let lift = read("GetBool", "IsPlayerInsideMovingElevator")?.is_true();
    Ok(ON_THE_GROUND.contains(&steps) && !lift)
}

/// Vira o jogador no lugar, em graus para a direita. Num veículo não faz nada. `false` = agora não dá.
fn turn(inside: &Inside, player: u64, degrees: f32) -> Result<bool, String> {
    let vehicle = inside.call(player, "GetMountedVehicle", &[])?.value()?;
    if vehicle.object().is_some() {
        return Ok(true);
    }
    if !may_turn(inside, player)? {
        return Ok(false);
    }
    let at = inside.call(player, "GetWorldPosition", &[])?.value()?;
    let yaw = inside.call(player, "GetWorldYaw", &[])?.value()?.float();
    let yaw = Arg::Float(yaw - degrees as f64);
    let angles = inside.structure("EulerAngles", &[("Yaw", yaw)])?;
    let facility = inside.system("gameTeleportationFacility")?;
    let to = [Arg::Object(player), Arg::Held(&at), Arg::Held(&angles)];
    inside.call(facility, "Teleport", &to)?;
    TURNS.fetch_add(1, Relaxed);
    Ok(true)
}

/// De onde e para onde a arma de fogo aponta, no mundo. `None` se ela está abaixada.
fn gun() -> Option<(Vec3, Vec3)> {
    if act::item() != Item::Gun {
        return None;
    }
    let aim = crate::aim_hook::aim_of(&HANDS.read()?)?;
    let view = WORLD.read()?;
    let hand = view.place(aim, &crate::axes());
    let eyes = view.place(Pose::IDENTITY, &crate::axes()).position;
    if !raised(hand.position, eyes) {
        return None;
    }
    Some((
        hand.position,
        hand.rotation.rotate(Vec3::new(0.0, 1.0, 0.0)),
    ))
}

/// Os civis perto, à vista: número e posição.
fn civilians(inside: &Inside, player: u64) -> Result<Vec<(u64, Vec3)>, String> {
    let query = inside.structure(
        "TargetSearchQuery",
        &[
            ("testedSet", Arg::Text("Visible")),
            ("maxDistance", Arg::Float(f64::from(NEAR) + 1.0)),
            ("ignoreInstigator", Arg::Bool(true)),
        ],
    )?;
    let targeting = inside.system("gametargetingTargetingSystem")?;
    let ask = [Arg::Object(player), Arg::Held(&query)];
    let found = inside.call(targeting, "GetTargetParts", &ask)?;
    let parts = found.outs.first().ok_or("sem a lista de alvos")?.items();
    let mut seen: Vec<u64> = Vec::new();
    let mut out = Vec::new();
    for part in &parts {
        let part = inside.call_static("TS_TargetPartInfo", "GetComponent", &[Arg::Held(part)])?;
        let Some(component) = part.value()?.object() else {
            continue;
        };
        let entity = inside.call(component, "GetEntity", &[])?.value()?;
        let Some(entity) = entity.object() else {
            continue;
        };
        let id = inside.call(entity, "GetEntityID", &[])?.value()?.id();
        if seen.contains(&id) {
            continue;
        }
        seen.push(id);
        let puppet = [Arg::Text("NPCPuppet")];
        let yes = |f: &str| -> Result<bool, String> {
            Ok(inside.call(entity, f, &[])?.value()?.is_true())
        };
        if !inside.call(entity, "IsA", &puppet)?.value()?.is_true()
            || !(yes("IsCrowd")? || yes("IsCivilian")?)
        {
            continue;
        }
        let at = inside.call(entity, "GetWorldPosition", &[])?.value()?;
        if let [x, y, z, ..] = at.floats()[..] {
            out.push((id, Vec3::new(x, y, z)));
        }
    }
    Ok(out)
}

/// Render-se, nas fases de medo do jogo (1 = afastar-se, 3 = fugir).
const SURRENDER: i64 = 2;

/// Diz à pessoa que há uma arma apontada para ela, ou que já não há. O estímulo do jogo para isso (`AimingAt`) só vale com V no
/// modo de mira dele e a pessoa no alvo da tela. Aqui vai a reação que ele teria pedido, já com a fase do medo.
fn tell(inside: &Inside, player: u64, notice: Notice) -> Result<(), String> {
    let (Notice::Aimed(id) | Notice::Stopped(id)) = notice;
    let person = inside.call_static("GameInstance", "FindEntityByID", &[Arg::Id(id)])?;
    let person = person.value()?;
    // Já foi embora.
    let Some(person) = person.object() else {
        return Ok(());
    };
    if let Notice::Stopped(_) = notice {
        let voice = inside
            .call(player, "GetStimBroadcasterComponent", &[])?
            .value()?;
        let voice = voice.object().ok_or("o jogador não emite estímulos")?;
        let send = [
            Arg::Object(player),
            Arg::Text("StopedAiming"),
            Arg::Object(person),
        ];
        inside.call(voice, "SendDrirectStimuliToTarget", &send)?;
        return Ok(());
    }
    const MISSING: &str = "sem o aviso de arma apontada";
    let stimulus = inside.create("senseStimuliEvent")?;
    let object = stimulus.object().ok_or(MISSING)?;
    let at = inside.call(player, "GetWorldPosition", &[])?.value()?;
    inside.set(object, "sourceObject", &Arg::Object(player))?;
    inside.set(object, "sourcePosition", &Arg::Held(&at))?;
    inside.set(object, "radius", &Arg::Float(NEAR.into()))?;
    inside.call(object, "SetStimType", &[Arg::Text("SpreadFear")])?;
    let event = inside.create("DelayedCrowdReactionEvent")?;
    let object = event.object().ok_or(MISSING)?;
    inside.set(object, "stimEvent", &Arg::Held(&stimulus))?;
    inside.set(object, "vehicleFearPhase", &Arg::Int(SURRENDER))?;
    inside.call(person, "QueueEvent", &[Arg::Held(&event)])?;
    THREATS.fetch_add(1, Relaxed);
    Ok(())
}

/// Larga a arma da mão como o "largar" do inventário: ela fica no chão e pode ser pega de volta. As icônicas e as de missão, nunca.
fn drop_weapon(inside: &Inside, player: u64) -> Result<(), String> {
    let items = inside.system("gameTransactionSystem")?;
    let held = right_hand(inside, player)?;
    let Some(weapon) = held.object() else {
        return Ok(());
    };
    let id = inside.call(weapon, "GetItemID", &[])?.value()?;
    for tag in ["Quest", "UnequipBlocked"] {
        let ask = [Arg::Object(player), Arg::Text(tag), Arg::Held(&id)];
        if inside.call(items, "HasTag", &ask)?.value()?.is_true() {
            return Err("esta arma não pode ser largada".into());
        }
    }
    let data = inside.call(weapon, "GetItemData", &[])?.value()?;
    let iconic = inside.call(weapon, "GetIsIconic", &[])?.value()?.is_true();
    let data_iconic = inside.call_static("RPGManager", "IsItemDataIconic", &[Arg::Held(&data)])?;
    if iconic || data_iconic.value()?.is_true() {
        return Err("uma arma icônica não é largada".into());
    }
    let action = inside.create("DropAction")?;
    let object = action.object().ok_or("sem a ação de largar")?;
    inside.call(
        object,
        "SetObjectActionID",
        &[Arg::Id(tweak_id("ItemAction.Drop"))],
    )?;
    inside.call(object, "SetExecutor", &[Arg::Object(player)])?;
    let owner = inside.call(player, "GetEntityID", &[])?.value()?;
    inside.call(object, "RegisterAsRequester", &[Arg::Held(&owner)])?;
    inside.call(object, "SetItemData", &[Arg::Held(&data)])?;
    inside.call(object, "ProcessRPGAction", &[])?;
    Ok(())
}

fn note<T>(result: Result<T, String>) -> Option<T> {
    result.map_err(failed).ok()
}

/// O último erro, para o registro.
pub(crate) fn failed(why: String) {
    ERRORS.fetch_add(1, Relaxed);
    *ERROR.lock().unwrap_or_else(PoisonError::into_inner) = why;
}

/// O que há nos espaços de arma.
type Slots = [Option<Piece>; 3];

/// Uma arma que já esteve na mão.
#[derive(Debug, Clone, Copy)]
struct Model {
    /// `gamedataItemType`.
    kind: i64,
    way: Way,
}

/// Pelo registro dela.
type Models = HashMap<u64, Model>;

/// O que há na mão e, se for uma arma de fogo, as balas e o mecanismo dela.
type InHand = (Item, Option<(reload::Gun, Layout)>);

fn in_hand(inside: &Inside, player: u64, models: &mut Models) -> Result<InHand, String> {
    let held = right_hand(inside, player)?;
    let Some(object) = held.object() else {
        return Ok((Item::Empty, None));
    };
    if inside.class_name(object).as_deref() != Some("gameweaponObject") {
        return Ok((Item::Unknown, None));
    }
    let whole = inside.call(object, "GetItemID", &[])?.value()?;
    let model = model(inside, object, &whole, models)?;
    let item = item(model.kind);
    let gun = (item == Item::Gun).then(|| note(magazine(inside, object, &whole, &model.way)));
    Ok((item, gun.flatten()))
}

fn model(inside: &Inside, weapon: u64, item: &Held, models: &mut Models) -> Result<Model, String> {
    let id = inside.field(item, "id")?.id();
    if let Some(model) = models.get(&id) {
        return Ok(*model);
    }
    let record = inside.call(weapon, "GetWeaponRecord", &[])?.value()?;
    let record = record.object().ok_or("arma sem registro")?;
    let of = inside.call(record, "ItemType", &[])?.value()?;
    let of = of.object().ok_or("arma sem tipo")?;
    let kind = inside.call(of, "Type", &[])?.value()?.int();
    let name = inside.call(record, "FriendlyName", &[])?.value()?;
    let way = weapons::of(&name.text().unwrap_or_default(), kind);
    let model = Model { kind, way };
    models.insert(id, model);
    Ok(model)
}

fn item(kind: i64) -> Item {
    match kind {
        FISTS | 16..=18 => Item::Arms,
        77 | 78 | 81 | 84 | 85 | 87..=90 | 94 | 99 | 100 => Item::Blade,
        FIRST_WEAPON..=100 => Item::Gun,
        // Algo que não é arma (um objeto de missão): os movimentos de arma não valem.
        _ => Item::Unknown,
    }
}

/// Uma arma num dos três espaços.
struct Carried {
    piece: Piece,
    key: u64,
    data: Held,
}

fn slots(inside: &Inside, player: u64) -> Result<[Option<Carried>; 3], String> {
    let equipment = equipment(inside)?;
    let system = equipment.object().ok_or("sem o sistema de equipamento")?;
    let items = inside.system("gameTransactionSystem")?;
    let mut out = [None, None, None];
    for (i, out) in out.iter_mut().enumerate() {
        let at = [Arg::Object(player), Arg::Int(WEAPONS), Arg::Int(i as i64)];
        let item = inside.call(system, "GetItemInEquipSlot", &at)?.value()?;
        if inside.field(&item, "id")?.id() == 0 {
            continue;
        }
        let ask = [Arg::Object(player), Arg::Held(&item)];
        let data = inside.call(items, "GetItemData", &ask)?.value()?;
        let Some(object) = data.object() else {
            continue;
        };
        let kind = inside.call(object, "GetItemType", &[])?.value()?.int();
        let tag = [
            Arg::Object(player),
            Arg::Text("OneHandedRangedWeapon"),
            Arg::Held(&item),
        ];
        let one_handed = inside.call(items, "HasTag", &tag)?.value()?.is_true();
        *out = weapons::piece(kind, one_handed)
            .map(|piece| {
                Ok::<_, String>(Carried {
                    piece,
                    key: item_key(inside, &item)?,
                    data,
                })
            })
            .transpose()?;
    }
    Ok(out)
}

fn weapons_worn(carried: [Option<Carried>; 3], places: [Option<Place>; 3]) -> Vec<Want> {
    let both = carried.into_iter().zip(places);
    both.filter_map(|(weapon, place)| {
        let weapon = weapon?;
        Some(Want {
            place: place?,
            kind: Kind::Weapon(weapon.piece),
            key: weapon.key,
            from: From::Data(weapon.data),
        })
    })
    .collect()
}

/// Os dados das armas equipadas, só para ler.
pub fn weapons_data(inside: &Inside, player: u64) -> Result<Vec<Held>, String> {
    let carried = slots(inside, player)?;
    Ok(carried.into_iter().flatten().map(|c| c.data).collect())
}

/// `EHotkey`: o consumível e a granada escolhidos nos atalhos.
const CONSUMABLE: i64 = 1;
const GADGET: i64 = 4;

/// A granada, o injetor e a munição da arma na mão, se V os tem.
fn others_worn(inside: &Inside, player: u64) -> Result<Vec<Want>, String> {
    let equipment = equipment(inside)?;
    let system = equipment.object().ok_or("sem o sistema de equipamento")?;
    let items = inside.system("gameTransactionSystem")?;
    let chosen = |hotkey: i64| -> Result<Option<(Held, Held)>, String> {
        let ask = [Arg::Object(player), Arg::Int(hotkey)];
        let item = inside.call(system, "GetItemIDFromHotkey", &ask)?.value()?;
        if inside.field(&item, "id")?.id() == 0 {
            return Ok(None);
        }
        let ask = [Arg::Object(player), Arg::Held(&item)];
        let data = inside.call(items, "GetItemData", &ask)?.value()?;
        Ok(data.object().is_some().then_some((item, data)))
    };
    let mut wants = Vec::new();
    if let Some((item, data)) = chosen(GADGET)? {
        wants.push(Want {
            place: Place::Chest,
            kind: Kind::Grenade,
            key: item_key(inside, &item)?,
            from: From::Data(data),
        });
    }
    if let Some((item, data)) = chosen(CONSUMABLE)? {
        wants.push(Want {
            place: Place::Arm,
            kind: Kind::Injector,
            key: item_key(inside, &item)?,
            from: From::Data(data),
        });
    }
    if let Some(item) = magazine_part(inside, player)? {
        wants.push(Want {
            place: Place::Belly,
            kind: Kind::Ammo,
            key: item_key(inside, &item)?,
            from: From::Part(item),
        });
    }
    Ok(wants)
}

/// A peça de carregador da arma na mão.
fn magazine_part(inside: &Inside, player: u64) -> Result<Option<Held>, String> {
    let weapon = right_hand(inside, player)?;
    let Some(weapon) = weapon.object() else {
        return Ok(None);
    };
    let data = inside.call(weapon, "GetItemData", &[])?.value()?;
    let Some(data) = data.object() else {
        return Ok(None);
    };
    let slot = [Arg::Id(tweak_id("AttachmentSlots.Magazine"))];
    if !inside
        .call(data, "HasPartInSlot", &slot)?
        .value()?
        .is_true()
    {
        return Ok(None);
    }
    let found = inside.call(data, "GetItemPart", &slot)?;
    let part = found.outs.first().ok_or("sem a peça da arma")?;
    let id = inside.call_static("gameInnerItemData", "GetItemID", &[Arg::Held(part)])?;
    Ok(Some(id.value()?))
}

fn equipment(inside: &Inside) -> Result<Held, String> {
    let all = inside.system("gameScriptableSystemsContainer")?;
    inside
        .call(all, "Get", &[Arg::Text("EquipmentSystem")])?
        .value()
}

/// O mesmo pedido que os atalhos do jogo fazem.
fn ask(inside: &Inside, player: u64, what: i64) -> Result<(), String> {
    let request = inside.create("EquipmentSystemWeaponManipulationRequest")?;
    let object = request.object().ok_or("sem o pedido de arma")?;
    inside.set(object, "requestType", &Arg::Int(what))?;
    inside.set(object, "owner", &Arg::Object(player))?;
    let equipment = equipment(inside)?;
    let system = equipment.object().ok_or("sem o sistema de equipamento")?;
    inside.call(system, "QueueRequest", &[Arg::Held(&request)])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_weapon_moves_like_what_it_is() {
        for (kind, moves) in [
            (82, Item::Gun),
            (97, Item::Gun),
            (84, Item::Blade),
            (100, Item::Blade),
            (16, Item::Arms),
            (3, Item::Unknown),
        ] {
            assert_eq!(item(kind), moves, "{kind}");
        }
    }

    #[test]
    fn a_holster_asks_for_its_weapon() {
        let watch = Watch {
            places: Places {
                at: [Place::Hip, Place::Shoulder, Place::OtherChest].map(Some),
                ..Places::default()
            },
            ..Watch::default()
        };
        assert_eq!(watch.request(Action::Draw(Place::Hip)), Some(28));
        assert_eq!(watch.request(Action::Draw(Place::Shoulder)), Some(29));
        assert_eq!(
            watch.request(Action::Draw(Place::OtherHip)),
            Some(LAST_WEAPON)
        );
        assert_eq!(watch.request(Action::Draw(Place::OtherChest)), Some(30));
        assert_eq!(watch.request(Action::Holster), Some(UNEQUIP));
        assert_eq!(watch.request(Action::Drop), None);
    }

    #[test]
    fn two_equal_pistols_are_not_the_same_gun() {
        assert_ne!(gun_id(5, 1), gun_id(5, 2));
        assert_ne!(gun_id(5, 1), gun_id(6, 1));
        assert_eq!(gun_id(0, 0), 1);
    }
}
