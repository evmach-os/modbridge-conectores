//! As regras de gestos dos projetos (`vr.rules`, CONTRACTS §27.6) neste jogo.
//!
//! ```text
//!  Slot (a rede deixa a tabela) ─► [Player::step, a cada leitura do controle] ─┬► botões que o jogo não deve ver
//!                                                                             ├► ações do jogo ─► moves
//!                                                                             └► ações do projeto ─► take ─► vr.rule
//! ```
//!
//! Sem tabela, [`Seen`] é todo zero e nada muda. Nada aqui aloca nem espera pela rede.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use mb_vr::math::Pose;
use mb_vr::{HandInput, InputState};
use mb_vr_hands::moves::Off;
use mb_vr_rules::{Action, Button, Fired, Follow, Frame, Hand, HandFrame, Reader, Rules, Slot};

use crate::body::Fit;
use crate::pad::{Mapper, Pulls, Requests};

/// O que uma regra pode mandar o jogo fazer. O que não cabe agora (recarregar sem arma de fogo) não faz nada.
pub const ACTIONS: [&str; 16] = [
    "weapon.draw",
    "weapon.holster",
    "weapon.reload",
    "weapon.drop",
    "grenade.throw",
    "heal",
    "melee.attack",
    "melee.quick",
    "arms.toggle",
    "launcher.toggle",
    "weapon.next",
    "phone.open",
    "vehicle.call",
    "radio.toggle",
    "map.open",
    "notice.open",
];

/// Os gestos padrão e o que fazem: primeiro os de [`mb_vr_hands::Gesture::ALL`], na ordem de lá. Os três últimos duram
/// enquanto a mão está ali: a ação deles não está em [`ACTIONS`], então só podem ser desligados.
pub const GESTURES: [(&str, &str); 13] = [
    ("draw", "weapon.draw"),
    ("holster", "weapon.holster"),
    ("throw", "grenade.throw"),
    ("heal", "heal"),
    ("reload", "weapon.reload"),
    ("swing", "melee.attack"),
    ("bash", "melee.quick"),
    ("fist", "arms.toggle"),
    ("other_fist", "launcher.toggle"),
    ("drop", "weapon.drop"),
    ("scan", "scan"),
    ("guard", "melee.block"),
    ("support", "aim.support"),
];

/// Ações do jogo numa leitura só. Mais que isto é regra repetida.
const AT_ONCE: usize = 4;
/// Saídas que esperam a thread que manda os eventos.
const WAITING: usize = 32;

/// O que fazer quando um gesto padrão sai.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Choice {
    #[default]
    Usual,
    Off,
    /// Posição em [`ACTIONS`].
    Game(usize),
    /// A regra do projeto que quer saber.
    Project(usize),
}

/// O que as regras fizeram nesta leitura. Esquerda, direita.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Seen {
    /// Para [`Pulls::rules`] e [`Mapper::rules`].
    pub triggers: [bool; 2],
    pub grips: [bool; 2],
    /// A mão está num aperto de uma regra: nenhum movimento começa nela.
    pub busy: [bool; 2],
    /// Está num lugar de uma regra.
    pub inside: [bool; 2],
    pub pulse: [f32; 2],
    /// Posições em [`ACTIONS`].
    pub actions: [Option<usize>; AT_ONCE],
    /// Na ordem de [`GESTURES`].
    pub gestures: [Choice; GESTURES.len()],
}

impl Seen {
    pub fn off(&self) -> Off {
        let off = |i: usize| self.gestures[i] == Choice::Off;
        Off {
            gestures: std::array::from_fn(off),
            scan: off(10),
            guard: off(11),
            support: off(12),
        }
    }
}

/// O leitor das regras de quem joga.
#[derive(Debug)]
pub struct Player {
    slot: Arc<Slot>,
    follow: Follow,
    reader: Reader,
    start: Option<Instant>,
    /// O analógico apertado é de uma regra, até soltar.
    sticks: [bool; 2],
}

impl Player {
    pub fn new(slot: Arc<Slot>) -> Self {
        Self {
            slot,
            follow: Follow::default(),
            reader: Reader::new(),
            start: None,
            sticks: [false; 2],
        }
    }

    /// Uma leitura, antes de [`Pulls::step`] e do [`Mapper`]. `on_foot` = o jogador anda e comanda o personagem; sem isso
    /// nenhuma regra vale. Tira de `input` os analógicos apertados que são de uma regra.
    #[expect(clippy::too_many_arguments)]
    pub fn step(
        &mut self,
        now: Instant,
        on_foot: bool,
        head: Option<Pose>,
        input: &mut InputState,
        fit: &Fit,
        (pulls, mapper): (&Pulls, &Mapper),
        requests: &Requests,
    ) -> Seen {
        let start = *self.start.get_or_insert(now);
        // O que já é de outra parte (uma coisa ao alcance, por exemplo) não é da regra.
        let hand = |h: usize, hand: &HandInput| {
            let mut buttons = [0.0; 3];
            if mapper.for_rules(h, requests) {
                buttons[Button::Grip as usize] = hand.squeeze;
            }
            if pulls.for_rules(h, requests) {
                buttons[Button::Trigger as usize] = hand.trigger;
            }
            buttons[Button::Stick as usize] = f32::from(u8::from(hand.stick_click));
            HandFrame {
                pose: hand.grip.map(|g| place(g.pose)),
                buttons,
            }
        };
        let frame = Frame {
            time_s: (now - start).as_secs_f64(),
            playing: on_foot,
            head: head.map(place),
            hands: [hand(0, &input.hands[0]), hand(1, &input.hands[1])],
        };
        let mut seen = Seen::default();
        self.follow.get(&self.slot);
        let rules = self.follow.shared();
        let out = self.reader.step(rules, &frame, &fit.rules(), |fired| {
            seen.pulse[usize::from(fired.hand == Hand::Right)] = 0.5;
            match rules.rule(fired.rule).action {
                Action::Game(action) => {
                    if let Some(free) = seen.actions.iter_mut().find(|a| a.is_none()) {
                        *free = Some(action);
                    }
                }
                Action::Project => tell(rules, fired),
                Action::Nothing => {}
            }
        });
        for (h, hand) in input.hands.iter_mut().enumerate() {
            let has = |bits: u8, button: Button| bits & button.bit() != 0;
            seen.triggers[h] = has(out.taken[h] | out.wants[h], Button::Trigger);
            seen.grips[h] = has(out.taken[h], Button::Grip);
            seen.busy[h] = out.taken[h] != 0;
            seen.inside[h] = out.inside[h];
            if out.entered[h] {
                seen.pulse[h] = seen.pulse[h].max(0.15);
            }
            let ours = has(out.taken[h], Button::Stick) || self.sticks[h];
            self.sticks[h] = ours && hand.stick_click;
            hand.stick_click &= !ours;
        }
        if on_foot && !rules.is_empty() {
            seen.gestures = choices(rules);
        }
        seen
    }

    /// Como em [`crate::moves::Moves::see_torso`]: regras e gestos concordam sobre onde ficam os coldres.
    pub fn see_torso(&mut self, torso: Option<(f32, f32)>) {
        self.reader.torso = torso;
    }

    /// Um gesto padrão que agora é do projeto saiu.
    pub fn fired(&self, rule: usize, hand: usize) {
        let hand = [Hand::Left, Hand::Right][hand];
        tell(self.follow.shared(), Fired { rule, hand });
    }

    /// Sem headset: o que estava no meio não conta.
    pub fn lost(&mut self) {
        self.reader = Reader::new();
        self.sticks = [false; 2];
    }
}

/// A capacidade guarda os gestos em ordem alfabética, e `Rules::gesture` conta por ela.
fn choices(rules: &Rules) -> [Choice; GESTURES.len()] {
    GESTURES.map(|(name, _)| {
        let at = GESTURES.iter().filter(|(other, _)| *other < name).count();
        match rules.gesture(at).map(|r| (r, rules.rule(r).action)) {
            None => Choice::Usual,
            Some((_, Action::Nothing)) => Choice::Off,
            Some((_, Action::Game(action))) => Choice::Game(action),
            Some((rule, Action::Project)) => Choice::Project(rule),
        }
    })
}

fn place(p: Pose) -> mb_gesture::Pose {
    let (at, r) = (p.position, p.rotation);
    mb_gesture::Pose {
        position: [at.x, at.y, at.z],
        rotation: [r.x, r.y, r.z, r.w],
    }
}

/// Os eventos para os projetos, com a tabela de onde saíram: ela pode mudar antes de alguém os levar.
static FIRED: Mutex<VecDeque<(Arc<Rules>, Fired)>> = Mutex::new(VecDeque::new());

fn tell(rules: &Arc<Rules>, fired: Fired) {
    let mut waiting = FIRED.lock().unwrap_or_else(PoisonError::into_inner);
    if waiting.len() >= WAITING {
        waiting.pop_front();
    }
    waiting.push_back((rules.clone(), fired));
}

/// Leva os eventos que esperam. Não segura a leitura do controle enquanto `each` roda.
pub fn take(each: &mut dyn FnMut(&Rules, Fired)) {
    loop {
        let one = FIRED
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front();
        let Some((rules, fired)) = one else { return };
        each(&rules, fired);
    }
}

static PLAYER: Mutex<Option<Player>> = Mutex::new(None);

/// De onde vêm as regras. `None` = os gestos padrão.
pub fn follow(slot: Option<Arc<Slot>>) {
    let mut waiting = FIRED.lock().unwrap_or_else(PoisonError::into_inner);
    waiting.clear();
    // Reservado aqui: a leitura do controle não aloca.
    waiting.reserve(WAITING);
    drop(waiting);
    *PLAYER.lock().unwrap_or_else(PoisonError::into_inner) = slot.map(Player::new);
}

/// `None` = não há regras para seguir. Só quem lê o controle usa.
#[cfg(all(windows, target_arch = "x86_64"))]
pub(crate) fn player<T>(f: impl FnOnce(&mut Player) -> T) -> Option<T> {
    PLAYER
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_mut()
        .map(f)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use mb_vr::math::{Quat, Vec3};
    use mb_vr::runtime::Grip;
    use mb_vr_hands::{Gesture, Spot};
    use mb_vr_rules::{Catalog, NONE, RuleSpec, When};

    use super::*;
    use crate::moves::{self, Around, Item, Moves, Out};
    use crate::pad::{Gamepad, KEYS, button};

    const HEAD: Pose = Pose {
        position: Vec3::new(0.0, 1.7, 0.0),
        rotation: Quat::IDENTITY,
    };
    const HIP: [f32; 3] = [0.22, -0.66, 0.0];
    const BACK: [f32; 3] = [0.0, -0.5, -0.2];
    const FRONT: [f32; 3] = [0.2, -0.3, 0.4];
    const RIGHT: usize = 1;

    /// Como a capacidade chega do outro lado: os gestos em ordem alfabética.
    fn catalog() -> Catalog {
        let mut gestures = GESTURES.map(|(g, a)| (g.to_string(), a.to_string()));
        gestures.sort();
        Catalog {
            actions: ACTIONS.map(String::from).to_vec(),
            gestures: gestures.to_vec(),
        }
    }

    fn change(gesture: &str, action: &str) -> RuleSpec {
        RuleSpec {
            gesture: gesture.into(),
            action: action.into(),
            ..RuleSpec::default()
        }
    }

    fn at_back(button: Button, action: &str) -> RuleSpec {
        RuleSpec {
            name: "costas".into(),
            place: "back".into(),
            action: action.into(),
            button,
            ..RuleSpec::default()
        }
    }

    fn build(specs: &[RuleSpec]) -> Rules {
        let owned: Vec<_> = specs.iter().map(|s| (1, s.clone())).collect();
        Rules::build(&catalog(), &owned).expect("tabela boa")
    }

    /// Uma pessoa parada, com as leituras na ordem de `hook::joined`.
    struct User {
        slot: Arc<Slot>,
        player: Player,
        pulls: Pulls,
        mapper: Mapper,
        moves: Moves,
        requests: Requests,
        now: Instant,
        input: InputState,
        at: [[f32; 3]; 2],
        item: Item,
        spot: Spot,
        /// O que saiu desde a última pergunta.
        pads: Vec<Gamepad>,
        outs: Vec<Out>,
    }

    impl User {
        fn new(item: Item, specs: &[RuleSpec]) -> Self {
            let slot = Arc::new(Slot::default());
            slot.set(build(specs));
            let mut u = Self {
                player: Player::new(slot.clone()),
                slot,
                pulls: Pulls::new(),
                mapper: Mapper::new(KEYS),
                moves: Moves::new(),
                requests: Requests::new(),
                now: Instant::now(),
                input: InputState::default(),
                at: [[-0.2, -0.3, 0.4], FRONT],
                item,
                spot: Spot::OnFoot,
                pads: Vec::new(),
                outs: Vec::new(),
            };
            u.wait(600);
            u.clear();
            u
        }

        fn clear(&mut self) {
            self.pads.clear();
            self.outs.clear();
        }

        fn frame(&mut self) {
            self.now += Duration::from_millis(11);
            for (hand, [x, y, z]) in self.input.hands.iter_mut().zip(self.at) {
                let pose = Pose::new(HEAD.position + Vec3::new(x, y, -z), Quat::IDENTITY);
                hand.aim = Some(pose);
                hand.grip = Some(Grip {
                    pose,
                    velocity: None,
                    angular_velocity: None,
                });
            }
            let (mut input, fit) = (self.input, Fit::default());
            let playing = self.spot != Spot::Menu;
            let on_foot = playing && self.spot.rules_apply();
            let parts = (&self.pulls, &self.mapper);
            let head = Some(HEAD);
            let seen = self.player.step(
                self.now,
                on_foot,
                head,
                &mut input,
                &fit,
                parts,
                &self.requests,
            );
            self.pulls.rules = seen.triggers;
            self.mapper.rules = seen.grips;
            self.mapper.playing = playing;
            self.pulls.step(&mut input, &self.requests);
            let pad = self.mapper.step(self.now, head, &input, &self.requests);
            for (hand, taken) in input.hands.iter_mut().zip(self.mapper.taken()) {
                hand.squeeze = if taken { 0.0 } else { hand.squeeze };
            }
            let around = Around {
                item: self.item,
                spot: self.spot,
                fit,
                claimed: [0, 1].map(|h| self.requests.claimed(h) || seen.busy[h]),
                gun: Default::default(),
            };
            self.moves.rules = seen;
            let out = self.moves.step(self.now, HEAD, &input, &around);
            self.pads.push(if playing { out.apply(pad) } else { pad });
            self.outs.push(out);
        }

        fn wait(&mut self, ms: u32) {
            for _ in 0..ms.div_ceil(11) {
                self.frame();
            }
        }

        fn hand(&mut self) -> &mut HandInput {
            &mut self.input.hands[RIGHT]
        }

        /// Fecha a mão direita num lugar e abre.
        fn grab(&mut self, at: [f32; 3]) {
            self.at[RIGHT] = at;
            self.wait(100);
            self.hand().squeeze = 1.0;
            self.wait(100);
            self.hand().squeeze = 0.0;
            self.wait(200);
        }

        fn asked(&self) -> Vec<moves::Action> {
            self.outs.iter().filter_map(|o| o.action).collect()
        }

        fn told(&self) -> usize {
            self.outs.iter().flat_map(|o| o.told).flatten().count()
        }

        fn buttons(&self) -> u16 {
            self.pads.iter().fold(0, |all, p| all | p.buttons)
        }

        fn trigger(&self) -> u8 {
            self.pads.iter().map(|p| p.right_trigger).max().unwrap_or(0)
        }
    }

    #[test]
    fn the_tables_agree_with_the_hands_and_the_protocol() {
        for (i, gesture) in Gesture::ALL.into_iter().enumerate() {
            assert_eq!((gesture as usize, GESTURES[i].0), (i, gesture.name()));
            assert!(
                ACTIONS.contains(&GESTURES[i].1),
                "troca-se: {}",
                GESTURES[i].1
            );
        }
        for (i, (name, action)) in GESTURES.into_iter().enumerate() {
            let chosen = choices(&build(&[change(name, NONE)]));
            for (j, choice) in chosen.into_iter().enumerate() {
                assert_eq!(choice == Choice::Off, i == j, "{name}");
            }
            if i >= Gesture::ALL.len() {
                assert!(!ACTIONS.contains(&action));
                let swap = [(1, change(name, "heal"))];
                assert!(Rules::build(&catalog(), &swap).is_err(), "{name} dura");
            }
        }
        assert_eq!(choices(&Rules::default()), [Choice::Usual; GESTURES.len()]);
    }

    #[test]
    fn a_gesture_turned_off_does_nothing_and_comes_back() {
        let mut u = User::new(Item::Empty, &[change("draw", NONE)]);
        u.grab(HIP);
        assert_eq!(u.asked(), []);
        assert_eq!(
            u.outs.iter().map(|o| o.pulse[RIGHT]).fold(0.0, f32::max),
            0.0
        );
        assert!(u.outs.iter().all(|o| o.body[RIGHT].is_none()));
        // O projeto parou.
        u.at[RIGHT] = FRONT;
        u.slot.clear();
        u.wait(100);
        u.clear();
        u.grab(HIP);
        assert_eq!(u.asked(), [moves::Action::Draw(crate::body::Place::Hip)]);
    }

    #[test]
    fn a_gesture_can_do_another_action_or_tell_the_project() {
        let mut u = User::new(Item::Empty, &[change("draw", "heal")]);
        u.grab(HIP);
        assert_eq!((u.asked(), u.buttons()), (vec![], button::UP));

        let mut u = User::new(Item::Empty, &[change("draw", "")]);
        u.grab(HIP);
        assert_eq!((u.asked(), u.buttons(), u.told()), (vec![], 0, 1));
    }

    #[test]
    fn states_can_be_turned_off() {
        let ear = [0.13, 0.0, 0.03];
        for (off, wanted) in [(false, button::LB), (true, 0)] {
            let rules = [change("scan", NONE)];
            let mut u = User::new(Item::Empty, if off { &rules } else { &[] });
            u.at[RIGHT] = ear;
            u.wait(500);
            assert_eq!(u.buttons(), wanted);
        }
    }

    #[test]
    fn a_new_place_takes_the_hand_and_asks_the_game_once() {
        let mut u = User::new(Item::Empty, &[at_back(Button::Grip, "weapon.draw")]);
        u.grab(BACK);
        assert_eq!(u.asked(), [moves::Action::DrawLast]);
        assert_eq!(u.buttons(), 0);
        // O que não cabe com esta arma não faz nada: X usaria a coisa à frente.
        let mut u = User::new(Item::Blade, &[at_back(Button::Grip, "weapon.reload")]);
        u.grab(BACK);
        assert_eq!((u.asked(), u.buttons()), (vec![], 0));
    }

    #[test]
    fn a_trigger_rule_never_leaks_a_shot() {
        // Aqui a mão pula de um lugar a outro, o que seria um golpe.
        let rules = [at_back(Button::Trigger, "heal"), change("bash", NONE)];
        let mut u = User::new(Item::Gun, &rules);
        // Fora do lugar é o gatilho de sempre, na mesma leitura e com o mesmo valor.
        for v in [0.02, 0.3, 1.0, 0.1, 0.0] {
            u.hand().trigger = v;
            u.clear();
            u.frame();
            assert_eq!(u.trigger(), (v * 255.0) as u8);
        }
        // No lugar, nem o começo do aperto passa; a regra sai uma vez, e o fim também não atira.
        u.at[RIGHT] = BACK;
        u.clear();
        for v in [0.0, 0.03, 0.2, 0.5, 0.59, 0.8, 1.0, 0.5, 0.2, 0.1, 0.0] {
            u.hand().trigger = v;
            u.frame();
        }
        u.wait(200);
        assert_eq!((u.trigger(), u.buttons()), (0, button::UP));
        // Meio aperto e solta: nada sai, nem da regra nem do jogo.
        u.clear();
        for v in [0.3, 0.55, 0.3, 0.0] {
            u.hand().trigger = v;
            u.frame();
        }
        assert_eq!((u.trigger(), u.buttons()), (0, 0));
        // Meio aperto, sai do lugar e aperta até o fim: nada, até soltar.
        u.hand().trigger = 0.4;
        u.frame();
        u.at[RIGHT] = FRONT;
        for v in [0.4, 0.9, 1.0, 0.5, 0.2] {
            u.hand().trigger = v;
            u.wait(30);
        }
        assert_eq!((u.trigger(), u.buttons()), (0, 0));
        u.hand().trigger = 0.0;
        u.frame();
        u.hand().trigger = 1.0;
        u.frame();
        assert_eq!(u.trigger(), 255, "solto, volta a atirar");
        // Um aperto que começou fora é do jogo até soltar, mesmo passando pelo lugar, mesmo só pela metade.
        for start in [1.0, 0.3] {
            u.hand().trigger = 0.0;
            u.at[RIGHT] = FRONT;
            u.wait(200);
            u.clear();
            u.hand().trigger = start;
            u.frame();
            u.at[RIGHT] = BACK;
            u.frame();
            u.hand().trigger = 0.9;
            u.wait(100);
            assert_eq!(u.pads.last().unwrap().right_trigger, 229);
            assert_eq!(u.buttons(), 0, "a regra não sai");
        }
    }

    #[test]
    fn a_grip_rule_leaves_the_trigger_alone() {
        let mut u = User::new(Item::Gun, &[at_back(Button::Grip, "heal")]);
        u.at[RIGHT] = BACK;
        u.wait(50);
        u.hand().trigger = 0.3;
        u.frame();
        assert_eq!(u.trigger(), 76);
    }

    #[test]
    fn a_press_ends_with_who_started_it() {
        // A tabela sai com a mão fechada: o resto do aperto não vira saque, tiro nem analógico.
        for button in Button::ALL {
            let mut u = User::new(Item::Gun, &[at_back(button, "")]);
            u.at[RIGHT] = BACK;
            u.wait(50);
            match button {
                Button::Grip => u.hand().squeeze = 1.0,
                Button::Trigger => u.hand().trigger = 1.0,
                Button::Stick => u.hand().stick_click = true,
            }
            u.wait(100);
            u.slot.clear();
            u.wait(100);
            u.at[RIGHT] = HIP;
            u.wait(200);
            assert_eq!(
                (u.asked(), u.trigger(), u.buttons()),
                (vec![], 0, 0),
                "{button:?}"
            );
        }
        // Algo ao alcance ganha da regra, e a regra não sai quando ele larga a mão.
        let mut u = User::new(Item::Empty, &[at_back(Button::Grip, "heal")]);
        u.at[RIGHT] = BACK;
        u.requests.claim([false, true]);
        u.wait(50);
        u.hand().squeeze = 1.0;
        u.wait(50);
        u.requests.claim([false; 2]);
        u.wait(200);
        assert_eq!(u.buttons(), 0);
    }

    #[test]
    fn no_rule_counts_in_a_menu_or_a_vehicle() {
        let rules = [change("draw", NONE), at_back(Button::Trigger, "heal")];
        for spot in [Spot::Menu, Spot::Riding, Spot::Driving, Spot::Carrying] {
            let mut u = User::new(Item::Empty, &rules);
            u.spot = spot;
            u.at[RIGHT] = BACK;
            u.wait(100);
            u.clear();
            u.hand().trigger = 1.0;
            u.wait(100);
            assert_eq!(u.buttons() & button::UP, 0);
            assert_eq!(u.trigger(), 255, "{spot:?}");
        }
        // Ao volante, sacar continua sendo segurar o lateral.
        let mut u = User::new(Item::Empty, &rules);
        u.spot = Spot::Driving;
        u.hand().squeeze = 1.0;
        u.wait(600);
        assert_eq!(u.buttons(), button::Y);
    }

    #[test]
    fn a_hold_rule_waits_and_the_events_keep_their_table() {
        let slow = RuleSpec {
            when: When::Hold,
            ..at_back(Button::Grip, "")
        };
        let mut u = User::new(Item::Empty, &[slow]);
        take(&mut |_, _| {});
        u.at[RIGHT] = BACK;
        u.wait(50);
        u.hand().squeeze = 1.0;
        u.wait(400);
        let mut names = Vec::new();
        let mut leave = || {
            take(&mut |rules, fired| {
                // Outros testes também usam a fila.
                let rule = rules.rule(fired.rule);
                names.push((rule.name.clone(), rule.when, fired.hand));
            });
            std::mem::take(&mut names)
        };
        let ours = ("costas".to_string(), Some(When::Hold), Hand::Right);
        assert!(!leave().contains(&ours));
        u.wait(200);
        u.slot.clear();
        u.wait(20);
        assert!(leave().contains(&ours));
    }
}
