//! O que cada movimento de [`mb_vr_hands::moves`] faz neste jogo: um botão, um gatilho ou um pedido ([`Action`]).
//!
//! | Movimento | Resultado |
//! | --- | --- |
//! | lateral num ombro, quadril ou lombar, com a mão da arma | saca a arma dali; com arma na mão, guarda |
//! | o mesmo no peito, lado oposto ao da arma | saca ou guarda a faca |
//! | levar a arma a um desses lugares e parar, ou soltar o lateral que a sacou | guarda |
//! | lateral no peito, lado da arma, e abrir a mão num arremesso para a frente | lança a granada; abrir a mão parada a guarda |
//! | outra mão na faixa do braço da arma, e levar ao pescoço ou à boca | cura, sem largar a arma |
//! | outra mão na barriga, e levar à arma | recarrega, por partes conforme a arma ([`mb_vr_hands::reload`]) |
//! | outra mão segura a frente da arma | a mira segue as duas mãos |
//! | mão ao lado da cabeça | scanner; gatilho da mão da arma = executar, analógico direito = escolher |
//! | golpe com arma branca ou implante de braço | ataque |
//! | golpe para a frente com arma de fogo | ataque corpo a corpo rápido |
//! | arma branca atravessada à frente, parada | bloqueio |
//! | mãos vazias: lateral e gatilho nas duas mãos, e o botão de baixo da mão da arma, por 0,5 s | implante de braço (repetir recolhe) |
//! | o mesmo, com o botão de baixo da outra mão | lança-projéteis |
//! | mão da arma abaixo do quadril e à frente, lateral apertado e botão de cima por 1 s (desligado por padrão) | larga a arma |
//!
//! Fechar a mão no ar é natural e não faz nada: nem o lateral, nem, sem arma na mão, o gatilho. Só fere alguém o que é
//! claramente de propósito: um golpe rápido, um arremesso, o gatilho de uma arma sacada.
//!
//! Num veículo os gatilhos são o acelerador e o freio, e uma mão no volante só dirige. Com a mão da arma fora dele:
//!
//! | Movimento | Resultado |
//! | --- | --- |
//! | lateral por 0,4 s | saca a arma do veículo ou a de mão; guarda a de mão |
//! | gatilho, com a arma sacada | atira |
//! | golpe para o lado, numa moto, com arma branca | ataque |
// TODO(fase-11, cyberpunk): guardar por gesto a arma presa ao veículo. O jogo só tem B duas vezes, que é também o "pular do
// veículo andando"; com o botão, quem decide é o jogador.

use std::time::{Duration, Instant};

use mb_vr::InputState;
use mb_vr::math::Pose;
use mb_vr_hands::Gesture;
use mb_vr_hands::fingers::Body as Has;
use mb_vr_hands::moves::{self as common, Fired, Way};
use mb_vr_hands::reload::{Kind, Layout, Load};

use crate::body::Place;
use crate::pad::{Gamepad, Scheme, button};
use crate::rules::{ACTIONS, Choice, Seen};

pub use mb_vr_hands::Item;
pub use mb_vr_hands::moves::{Around, supports};

/// Um pedido ao jogo que não existe como botão.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Draw(Place),
    /// A última arma usada.
    DrawLast,
    Holster,
    Arms,
    Launcher,
    /// Largar no chão a arma da mão.
    Drop,
    /// Pôr balas na arma, sem a animação do jogo.
    Load(Load),
}

/// O que mudar no controle, e o que mais fazer, nesta leitura.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Out {
    hide: u16,
    press: u16,
    /// Gatilhos do jogo no lugar dos do usuário.
    triggers: [Option<u8>; 2],
    /// O analógico direito virou direcional.
    still: bool,
    pub action: Option<Action>,
    /// Vibração por mão, de 0 a 1.
    pub pulse: [f32; 2],
    /// A outra mão firma a arma: a mira passa pelas duas.
    pub support: bool,
    /// Um golpe saiu nesta leitura.
    pub struck: bool,
    /// O que o lugar onde cada mão está tem para ela, e se ela carrega algo dali. Só para desenhar os dedos.
    pub body: [Option<Has>; 2],
    pub carrying: [bool; 2],
    /// Gestos que agora são de um projeto: a regra e a mão.
    pub told: [Option<(usize, usize)>; 2],
    /// As mãos cuidam da recarga desta arma.
    pub by_parts: bool,
}

impl Out {
    pub fn apply(&self, mut pad: Gamepad) -> Gamepad {
        pad.buttons = pad.buttons & !self.hide | self.press;
        let [left, right] = self.triggers;
        pad.left_trigger = left.unwrap_or(pad.left_trigger);
        pad.right_trigger = right.unwrap_or(pad.right_trigger);
        if self.still {
            pad.right = [0; 2];
        }
        pad
    }
}

/// Um botão apertado por nós, até quando.
#[derive(Debug, Clone, Copy)]
enum Tap {
    Button(u16),
    Attack,
}

/// Tempo de um toque: o jogo o vê em qualquer taxa de quadros.
const TAP: Duration = Duration::from_millis(100);
/// O aperto que o jogo entende como lançar.
const THROW_PRESS: Duration = Duration::from_millis(300);
/// Um toque abre o menu do personagem; segurar 0,4 s, o mapa.
const MAP_PRESS: Duration = Duration::from_millis(550);

/// Um toque só abre um aviso que esteja na tela; segurar 0,5 s, o telefone.
const PHONE_PRESS: Duration = Duration::from_millis(650);

/// O que um gesto faz.
#[derive(Debug, Clone, Copy)]
enum Do {
    Press(Tap, Duration),
    Ask(Action),
}

/// O que cada gesto faz neste jogo.
fn usual(fired: Fired, load: Option<Load>, around: &Around, scheme: Scheme) -> Do {
    let (item, spot) = (around.item, around.spot);
    let tap = |bits| Do::Press(Tap::Button(bits), TAP);
    match (fired.gesture, fired.place) {
        // Sem saber o que há na mão, ou ao volante, vale o botão do jogo.
        (Gesture::Draw, Some(place)) if item != Item::Unknown => Do::Ask(Action::Draw(place)),
        (Gesture::Draw, _) => tap(button::Y),
        (Gesture::Holster, _) => Do::Ask(Action::Holster),
        (Gesture::Throw, _) => Do::Press(Tap::Button(button::RB), THROW_PRESS),
        (Gesture::Heal, _) => tap(button::UP),
        (Gesture::Reload, _) if around.gun.kind != Kind::Simple => {
            Do::Ask(Action::Load(load.unwrap_or(Load::Fill)))
        }
        (Gesture::Reload, _) => tap(button::X),
        (Gesture::Swing, _) if spot.in_vehicle() => tap(button::RB),
        (Gesture::Swing, _) => Do::Press(Tap::Attack, TAP),
        (Gesture::Bash, _) => tap(scheme.quick_melee()),
        // Repetir recolhe.
        (Gesture::FistMain, _) if item == Item::Arms => Do::Ask(Action::Holster),
        (Gesture::FistMain, _) => Do::Ask(Action::Arms),
        (Gesture::FistOther, _) => Do::Ask(Action::Launcher),
        (Gesture::Drop, _) => Do::Ask(Action::Drop),
    }
}

/// O que uma ação pedida por uma regra faz. `None` = não cabe com o que há na mão: X sem arma de fogo, por exemplo, usaria a
/// coisa à frente em vez de recarregar.
fn wanted(action: usize, item: Item, scheme: Scheme) -> Option<Do> {
    use Item::{Arms, Blade, Empty, Gun, Unknown};
    let tap = |bits| Do::Press(Tap::Button(bits), TAP);
    Some(match (ACTIONS[action], item) {
        ("weapon.draw", Unknown) => tap(button::Y),
        ("weapon.draw", Empty) => Do::Ask(Action::DrawLast),
        ("weapon.holster", Gun | Blade | Arms) => Do::Ask(Action::Holster),
        ("weapon.reload", Gun) => tap(button::X),
        ("weapon.drop", Gun | Blade) => Do::Ask(Action::Drop),
        ("grenade.throw", _) => Do::Press(Tap::Button(button::RB), THROW_PRESS),
        ("heal", _) => tap(button::UP),
        ("melee.attack", Blade | Arms) => Do::Press(Tap::Attack, TAP),
        ("melee.quick", Gun) => tap(scheme.quick_melee()),
        ("arms.toggle", Arms) => Do::Ask(Action::Holster),
        ("arms.toggle", _) => Do::Ask(Action::Arms),
        ("launcher.toggle", _) => Do::Ask(Action::Launcher),
        ("weapon.next", _) => tap(button::Y),
        ("phone.open", _) => Do::Press(Tap::Button(button::DOWN), PHONE_PRESS),
        ("notice.open", _) => tap(button::DOWN),
        ("vehicle.call", _) => tap(button::RIGHT),
        ("radio.toggle", _) => tap(button::LEFT),
        ("map.open", _) => Do::Press(Tap::Button(button::START), MAP_PRESS),
        _ => return None,
    })
}

#[derive(Debug, Default)]
pub struct Moves {
    /// O que as regras dos projetos fizeram nesta leitura.
    pub rules: Seen,
    /// O esquema de controle do jogo: diz em que botão cada ação está.
    pub scheme: Scheme,
    moves: common::Moves,
    tap: Option<(Tap, Instant)>,
}

impl Moves {
    pub fn new() -> Self {
        Self::default()
    }

    /// O rumo do corpo que os gestos usam; o corpo desenhado usa o mesmo.
    pub fn yaw(&self) -> f32 {
        self.moves.yaw()
    }

    /// Para onde o tronco está virado, se alguém o vê. Vale até a próxima chamada.
    pub fn see_torso(&mut self, torso: Option<(f32, f32)>) {
        self.moves.torso = torso;
    }

    /// O mecanismo da arma na mão. Vale até a próxima chamada.
    pub fn see_gun(&mut self, layout: Layout) {
        self.moves.layout = layout;
    }

    /// Soltar o lateral não guarda a arma: a pessoa quer assim. Vale até a próxima chamada.
    pub fn see_keep(&mut self, keep: bool) {
        self.moves.keep = keep;
    }

    /// Onde está agora cada coisa à vista no corpo, no espaço do headset.
    pub fn see_body(&mut self, seen: crate::body::Seen) {
        self.moves.seen = seen;
    }

    /// Que lugares do corpo têm algo: sem ver, é a vibração que diz.
    pub fn see_stock(&mut self, stock: [bool; crate::body::PLACE_COUNT]) {
        self.moves.stock = Some(stock);
    }

    pub fn step(&mut self, now: Instant, head: Pose, input: &InputState, around: &Around) -> Out {
        self.moves.off = self.rules.off();
        let seen = self.moves.step(now, head, input, around);
        let mut out = Out {
            // Com o scanner aberto, o analógico direito escolhe em vez de virar.
            still: seen.scan.is_some(),
            triggers: seen.mute.map(|mute| mute.then_some(0)),
            pulse: seen.pulse,
            support: seen.support,
            struck: seen
                .fired()
                .any(|f| matches!(f.gesture, Gesture::Swing | Gesture::Bash)),
            body: seen.body,
            carrying: seen.carrying,
            by_parts: self.moves.reloads_by_parts(),
            ..Out::default()
        };
        for (on, bit) in [
            (seen.fists[0], button::X),
            (seen.fists[1], button::A),
            // O botão que largou, ou quase, não agacha nem esquiva.
            (seen.dropping, button::B),
        ] {
            out.hide |= if on { bit } else { 0 };
        }
        if let Some(scan) = seen.scan {
            out.press |= button::LB | if scan.run { button::X } else { 0 };
            out.press |= match scan.pick {
                Some(Way::Up) => button::UP,
                Some(Way::Down) => button::DOWN,
                Some(Way::Left) => button::LEFT,
                Some(Way::Right) => button::RIGHT,
                None => 0,
            };
        }
        if seen.shoot {
            out.press |= button::RB;
        }
        if seen.guard {
            out.triggers[0] = Some(u8::MAX);
        }

        if seen.restarted {
            self.tap = None;
        }
        let mut run = |what| match what {
            Some(Do::Press(tap, time)) => self.tap = Some((tap, now + time)),
            Some(Do::Ask(action)) => out.action = Some(action),
            None => {}
        };
        for action in self.rules.actions.into_iter().flatten() {
            run(wanted(action, around.item, self.scheme));
        }
        for (i, fired) in seen.fired().enumerate() {
            match self.rules.gestures[fired.gesture as usize] {
                Choice::Usual => run(Some(usual(fired, seen.load, around, self.scheme))),
                Choice::Game(action) => run(wanted(action, around.item, self.scheme)),
                Choice::Project(rule) => out.told[i] = Some((rule, fired.hand)),
                Choice::Off => {}
            }
        }
        self.tap = self.tap.filter(|&(_, until)| now < until);
        match self.tap {
            Some((Tap::Button(bits), _)) => out.press |= bits,
            Some((Tap::Attack, _)) => out.triggers[1] = Some(u8::MAX),
            None => {}
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::body::Fit;
    use mb_vr::math::{Quat, Vec3};
    use mb_vr::runtime::Grip;
    use mb_vr_hands::Spot;
    use mb_vr_hands::reload::Gun;

    const HEAD: Pose = Pose {
        position: Vec3::new(0.0, 1.7, 0.0),
        rotation: Quat::IDENTITY,
    };
    const FRONT: [f32; 3] = [0.2, -0.3, 0.4];
    const HIP: [f32; 3] = [0.22, -0.66, 0.0];
    /// Onde ficam a munição, a lâmina curta e o injetor, com a mão da arma em [`FRONT`].
    const BELLY: [f32; 3] = [0.0, -0.55, 0.17];
    const KNIFE: [f32; 3] = [-0.10, -0.36, 0.12];
    const ARM: [f32; 3] = [0.28, -0.32, 0.02];

    /// Um usuário de mentira: move as mãos e lê os botões a 90 por segundo.
    struct User {
        moves: Moves,
        now: Instant,
        input: InputState,
        at: [[f32; 3]; 2],
        item: Item,
        fit: Fit,
        claimed: [bool; 2],
        spot: Spot,
        gun: Gun,
    }

    impl User {
        fn new(item: Item) -> Self {
            let mut u = Self {
                moves: Moves::new(),
                now: Instant::now(),
                input: InputState::default(),
                at: [[-0.2, -0.3, 0.4], FRONT],
                item,
                fit: Fit::default(),
                claimed: [false; 2],
                spot: Spot::OnFoot,
                gun: Gun::default(),
            };
            u.wait(200);
            u
        }

        fn aim(&mut self, h: usize, rotation: Quat) {
            let [x, y, z] = self.at[h];
            let pose = Pose::new(HEAD.position + Vec3::new(x, y, -z), rotation);
            self.input.hands[h].aim = Some(pose);
            self.input.hands[h].grip = Some(Grip {
                pose,
                velocity: None,
                angular_velocity: None,
            });
        }

        fn frame(&mut self) -> Out {
            for h in [0, 1] {
                let r = self.input.hands[h]
                    .aim
                    .map_or(Quat::IDENTITY, |a| a.rotation);
                self.aim(h, r);
            }
            self.now += Duration::from_micros(11_111);
            let around = Around {
                item: self.item,
                spot: self.spot,
                fit: self.fit,
                claimed: self.claimed,
                gun: self.gun,
            };
            self.moves.step(self.now, HEAD, &self.input, &around)
        }

        /// Tudo o que saiu em `ms`.
        fn wait(&mut self, ms: u32) -> Vec<Out> {
            (0..ms.div_ceil(11)).map(|_| self.frame()).collect()
        }

        fn go(&mut self, h: usize, to: [f32; 3], ms: u32) -> Vec<Out> {
            let (from, n) = (self.at[h], ms.div_ceil(11));
            (1..=n)
                .map(|i| {
                    let t = i as f32 / n as f32;
                    self.at[h] = std::array::from_fn(|k| from[k] + (to[k] - from[k]) * t);
                    self.frame()
                })
                .collect()
        }

        fn squeeze(&mut self, h: usize, on: bool) -> Vec<Out> {
            self.input.hands[h].squeeze = f32::from(u8::from(on));
            self.wait(60)
        }
    }

    #[test]
    fn a_claimed_hand_starts_nothing() {
        const EAR: [f32; 3] = [0.13, 0.0, 0.03];
        let mut u = User::new(Item::Unknown);
        u.claimed = [false, true];
        u.go(1, EAR, 300);
        assert!(!pressed(&u.wait(1000), button::LB), "telefone, não scanner");
        // Solta: conta de novo, do começo.
        u.claimed = [false; 2];
        assert!(!pressed(&u.wait(150), button::LB));
        assert!(pressed(&u.wait(300), button::LB));
        // Aberto antes do pedido, continua até a mão sair.
        u.claimed = [false, true];
        assert!(u.wait(300).iter().all(|o| o.press & button::LB != 0));
        u.go(1, FRONT, 300);
        u.go(1, EAR, 300);
        assert!(!pressed(&u.wait(1000), button::LB));
        // O pedido no meio da espera a zera.
        let mut u = User::new(Item::Unknown);
        u.go(1, EAR, 100);
        u.wait(100);
        u.claimed = [false, true];
        assert!(!pressed(&u.wait(1000), button::LB));

        // Coldre e golpe.
        for (claimed, wanted) in [(true, vec![]), (false, vec![Action::Draw(Place::Hip)])] {
            let mut u = User::new(Item::Empty);
            u.claimed = [false, claimed];
            u.go(1, HIP, 400);
            assert_eq!(actions(&u.squeeze(1, true)), wanted);
        }
    }

    #[test]
    fn a_weapon_is_dropped_only_on_purpose() {
        const LOW: [f32; 3] = [0.1, -0.85, 0.35];
        /// O que a pessoa solta no meio.
        #[derive(Clone, Copy, PartialEq)]
        enum Quit {
            Never,
            Squeeze,
            Button,
            Place,
        }
        let hold = |item, on: bool, at: [f32; 3], button: bool, quit: Quit| {
            let mut u = User::new(item);
            u.fit.can_drop = on;
            u.go(1, at, 700);
            let mut seen = u.squeeze(1, true);
            u.input.hands[1].secondary = button;
            seen.extend(u.wait(600));
            match quit {
                Quit::Never => {}
                Quit::Squeeze => u.input.hands[1].squeeze = 0.0,
                Quit::Button => u.input.hands[1].secondary = false,
                Quit::Place => seen.extend(u.go(1, FRONT, 300)),
            }
            seen.extend(u.wait(3000));
            seen
        };
        let drops = |seen: &[Out]| actions(seen).contains(&Action::Drop);
        for item in [Item::Gun, Item::Blade] {
            let seen = hold(item, true, LOW, true, Quit::Never);
            assert_eq!(actions(&seen), [Action::Drop], "uma vez só");
            // Avisa cada vez mais forte, e o botão não agacha.
            let pulses: Vec<_> = seen.iter().map(|o| o.pulse[1]).collect();
            assert!(pulses[20] < pulses[60] && pulses[60] < pulses[85]);
            assert!(seen[10..].iter().all(|o| o.hide & button::B != 0));
            for quit in [Quit::Squeeze, Quit::Button, Quit::Place] {
                assert!(!drops(&hold(item, true, LOW, true, quit)));
            }
            // Descansando: braço baixo, com o lateral apertado, por muito tempo.
            assert!(!drops(&hold(item, true, LOW, false, Quit::Never)));
            assert!(!drops(&hold(
                item,
                true,
                [0.25, -0.8, 0.0],
                true,
                Quit::Never
            )));
            assert!(!drops(&hold(item, true, FRONT, true, Quit::Never)));
            // Sem pedir no `vr.toml`.
            assert!(!drops(&hold(item, false, LOW, true, Quit::Never)));
        }
        for item in [Item::Empty, Item::Arms, Item::Unknown] {
            assert!(!drops(&hold(item, true, LOW, true, Quit::Never)));
        }
    }

    fn actions(outs: &[Out]) -> Vec<Action> {
        outs.iter().filter_map(|o| o.action).collect()
    }

    fn pressed(outs: &[Out], bits: u16) -> bool {
        outs.iter().any(|o| o.press & bits != 0)
    }

    /// Nada apertado por nós.
    fn quiet(outs: &[Out]) -> bool {
        let still = |o: &Out| o.press == 0 && o.triggers.iter().all(|t| t.unwrap_or(0) == 0);
        outs.iter().all(still)
    }

    #[test]
    fn the_hip_draws_and_puts_away() {
        let mut u = User::new(Item::Empty);
        assert!(quiet(&u.go(1, HIP, 500)));
        let out = u.squeeze(1, true);
        assert_eq!(actions(&out), [Action::Draw(Place::Hip)], "uma vez só");
        assert!(quiet(&out));
        // Com uma arma que veio de outro jeito, o lateral no quadril a guarda.
        let mut u = User::new(Item::Gun);
        u.go(1, HIP, 200);
        assert_eq!(actions(&u.squeeze(1, true)), [Action::Holster]);
        // Sem saber a arma, vale o botão do jogo.
        let mut u = User::new(Item::Unknown);
        u.go(1, HIP, 500);
        assert!(pressed(&u.squeeze(1, true), button::Y));
    }

    /// Saca do quadril e leva a arma à frente, com o lateral apertado.
    fn drawn() -> User {
        let mut u = User::new(Item::Empty);
        u.go(1, HIP, 500);
        assert_eq!(actions(&u.squeeze(1, true)), [Action::Draw(Place::Hip)]);
        u.item = Item::Gun;
        let mut out = u.wait(600);
        out.extend(u.go(1, FRONT, 300));
        out.extend(u.wait(3000));
        assert!(actions(&out).is_empty(), "sacar não guarda");
        u
    }

    #[test]
    fn letting_go_of_the_grip_puts_the_weapon_away() {
        let mut u = drawn();
        // O dedo escorrega por um instante.
        u.input.hands[1].squeeze = 0.0;
        let mut out = u.wait(80);
        out.extend(u.squeeze(1, true));
        out.extend(u.wait(1000));
        assert!(actions(&out).is_empty());
        // Sem ver o controle, não se sabe se soltou.
        u.input.hands[1].squeeze = 0.0;
        u.squeeze(1, false);
        let out = u.wait(1000);
        assert_eq!(actions(&out), [Action::Holster], "uma vez só");
        // Soltou antes de a arma chegar à mão.
        let mut u = User::new(Item::Empty);
        u.go(1, HIP, 500);
        u.squeeze(1, true);
        u.squeeze(1, false);
        u.wait(300);
        u.item = Item::Gun;
        assert_eq!(actions(&u.wait(500)), [Action::Holster]);
        // A que veio da roda ou de um botão não some sozinha: a regra começa no primeiro aperto.
        let mut u = User::new(Item::Gun);
        assert!(actions(&u.wait(5000)).is_empty());
        assert!(actions(&u.squeeze(1, true)).is_empty());
        u.squeeze(1, false);
        assert_eq!(actions(&u.wait(500)), [Action::Holster]);
        // "Até eu guardar": só no lugar dela.
        let mut u = drawn();
        u.moves.see_keep(true);
        let mut out = u.squeeze(1, false);
        out.extend(u.wait(3000));
        assert!(actions(&out).is_empty());
        u.go(1, HIP, 100);
        assert_eq!(actions(&u.squeeze(1, true)), [Action::Holster]);
    }

    #[test]
    fn a_weapon_taken_to_a_holster_is_put_away_without_a_button() {
        for closed in [true, false] {
            let mut u = if closed {
                drawn()
            } else {
                User::new(Item::Gun)
            };
            let mut out = u.go(1, HIP, 400);
            out.extend(u.wait(1500));
            assert_eq!(actions(&out), [Action::Holster], "uma vez só");
            // E não saca de novo com o mesmo aperto.
            u.item = Item::Empty;
            assert!(actions(&u.wait(1000)).is_empty());
        }
        // Só passar por ali não guarda.
        let mut u = drawn();
        let mut out = u.go(1, HIP, 300);
        out.extend(u.go(1, [0.3, -0.2, 0.4], 300));
        out.extend(u.wait(500));
        assert!(actions(&out).is_empty());
    }

    #[test]
    fn a_hand_with_a_gun_closed_in_the_air_does_nothing() {
        let mut u = User::new(Item::Gun);
        assert!(quiet(&u.squeeze(1, true)));
        u.at[0] = [-0.4, -0.3, 0.3];
        assert!(quiet(&u.squeeze(0, true)));
    }

    #[test]
    fn a_grenade_needs_the_whole_throw() {
        const CHEST: [f32; 3] = [0.10, -0.36, 0.12];
        const BACK: [f32; 3] = [-0.35, 0.05, 0.0];
        const OUT: [f32; 3] = [-0.25, 0.05, 0.6];
        let rb = |outs: &[Out]| pressed(outs, button::RB);
        for (item, h) in [(Item::Gun, 0), (Item::Empty, 0), (Item::Empty, 1)] {
            let take = |spot| {
                let mut u = User::new(item);
                u.spot = spot;
                u.go(h, CHEST, 400);
                assert!(!rb(&u.squeeze(h, true)), "pegar não lança");
                assert!(!rb(&u.go(h, BACK, 400)));
                u
            };
            let mut u = take(Spot::OnFoot);
            assert!(!rb(&u.go(h, OUT, 180)), "só ao abrir a mão");
            let out = u.squeeze(h, false);
            assert!(rb(&out));
            assert!(rb(&u.wait(150)), "aperto longo o bastante");
            assert!(!rb(&u.wait(500)[20..]));

            // Desistiu: abriu a mão parada, devagar, de volta ao peito ou depois de esperar.
            let mut u = take(Spot::OnFoot);
            assert!(!rb(&u.squeeze(h, false)) && !rb(&u.wait(500)));
            let mut u = take(Spot::OnFoot);
            u.go(h, OUT, 900);
            assert!(!rb(&u.squeeze(h, false)));
            let mut u = take(Spot::OnFoot);
            u.go(h, CHEST, 150);
            assert!(!rb(&u.squeeze(h, false)));
            let mut u = take(Spot::OnFoot);
            u.go(h, OUT, 180);
            u.wait(400);
            assert!(!rb(&u.squeeze(h, false)) && !rb(&u.wait(500)));
            // Num veículo, RB é a arma dele.
            let mut u = take(Spot::Riding);
            u.go(h, OUT, 180);
            assert!(!rb(&u.squeeze(h, false)) && !rb(&u.wait(500)));
        }
    }

    #[test]
    fn a_fist_in_the_air_does_nothing() {
        // O controle como sai do tradutor: os laterais já não vêm, e o gatilho vem.
        let pad = Gamepad {
            right_trigger: 255,
            ..Default::default()
        };
        let both = Gamepad {
            left_trigger: 255,
            ..pad
        };
        assert_eq!(
            User::new(Item::Empty).frame().apply(both),
            Gamepad::default()
        );
        assert_eq!(User::new(Item::Gun).frame().apply(both), both);
        for item in [Item::Empty, Item::Arms] {
            for hands in [[true, false], [false, true], [true, true]] {
                let mut u = User::new(item);
                u.at[1] = [0.4, -0.4, 0.3];
                u.wait(300);
                for (h, on) in hands.into_iter().enumerate() {
                    u.input.hands[h].squeeze = f32::from(u8::from(on));
                    u.input.hands[h].trigger = f32::from(u8::from(on));
                }
                let mut out = u.wait(3000);
                out.extend(u.go(1, [0.4, -0.2, 0.45], 600));
                out.extend(u.go(0, [-0.3, -0.2, 0.6], 600));
                assert!(
                    quiet(&out) && actions(&out).is_empty(),
                    "{item:?} {hands:?}"
                );
                assert!(out.iter().all(|o| o.apply(pad) == Gamepad::default()));
            }
        }
        // Numa arma sacada o gatilho é o dela, e num veículo é o acelerador.
        let mut u = User::new(Item::Gun);
        assert_eq!(u.frame().apply(pad), pad);
        let mut u = User::new(Item::Empty);
        u.spot = Spot::Driving;
        assert_eq!(u.frame().apply(pad), pad);
        // E um golpe ali não acelera.
        u.item = Item::Blade;
        assert!(u.go(1, [-0.4, -0.3, 0.4], 160).iter().all(|o| !o.struck));
        // Quem carrega alguém o arremessa com o gatilho, não com o punho.
        let mut u = User::new(Item::Empty);
        u.spot = Spot::Carrying;
        assert_eq!(u.frame().apply(pad), pad);
        u.input.hands[1].squeeze = 1.0;
        assert_eq!(u.frame().apply(pad), Gamepad::default());
    }

    /// Ao volante: os botões que saem com o gatilho todo apertado no controle.
    fn driven(u: &mut User) -> Gamepad {
        let pull = u.input.hands[1].trigger;
        u.frame().apply(Gamepad {
            right_trigger: (pull * 255.0) as u8,
            ..Default::default()
        })
    }

    #[test]
    fn at_the_wheel_a_held_hand_draws_and_puts_away() {
        let hold = |spot, item, ms| {
            let mut u = User::new(item);
            u.spot = spot;
            u.input.hands[1].squeeze = 1.0;
            let out = u.wait(ms);
            (pressed(&out, button::Y), actions(&out))
        };
        assert_eq!(hold(Spot::Driving, Item::Empty, 300), (false, vec![]));
        assert_eq!(hold(Spot::Driving, Item::Empty, 1500), (true, vec![]));
        let away = (false, vec![Action::Holster]);
        assert_eq!(hold(Spot::DriverCombat, Item::Gun, 1500), away, "uma vez");
        assert_eq!(hold(Spot::DriverCombat, Item::Gun, 300), (false, vec![]));
        // A arma do veículo só se guarda pelo botão.
        assert_eq!(hold(Spot::DriverCombat, Item::Empty, 900), (false, vec![]));
        // Passageiro, ou a outra mão.
        assert_eq!(hold(Spot::Riding, Item::Empty, 900), (false, vec![]));
        let mut u = User::new(Item::Empty);
        u.spot = Spot::Driving;
        u.input.hands[0].squeeze = 1.0;
        assert!(quiet(&u.wait(900)));
    }

    #[test]
    fn at_the_wheel_only_a_drawn_weapon_shoots() {
        let (gas, shot) = (
            Gamepad {
                right_trigger: 255,
                ..Default::default()
            },
            Gamepad {
                buttons: button::RB,
                ..Default::default()
            },
        );
        for item in [Item::Gun, Item::Empty] {
            let mut u = User::new(item);
            u.spot = Spot::Driving;
            u.input.hands[1].trigger = 1.0;
            assert_eq!(driven(&mut u), gas);
            // A arma saiu com o pé no acelerador: esse aperto continua acelerando.
            u.spot = Spot::DriverCombat;
            assert_eq!(driven(&mut u), gas);
            u.input.hands[1].trigger = 0.0;
            driven(&mut u);
            u.input.hands[1].trigger = 0.3;
            assert_eq!(driven(&mut u), Gamepad::default(), "ainda não puxou");
            u.input.hands[1].trigger = 1.0;
            assert_eq!(driven(&mut u), shot);
            u.spot = Spot::Driving;
            assert_eq!(driven(&mut u), Gamepad::default(), "nem tiro nem gás");
        }
        // A mão no volante chega sem posição: o gatilho acelera, mesmo com a arma sacada.
        let mut u = User::new(Item::Gun);
        u.spot = Spot::DriverCombat;
        u.wait(100);
        let step = |u: &mut User| {
            u.now += Duration::from_millis(11);
            u.input.hands[1].grip = None;
            u.input.hands[1].aim = None;
            u.input.hands[1].trigger = 1.0;
            let around = Around {
                item: u.item,
                spot: u.spot,
                ..Default::default()
            };
            u.moves.step(u.now, HEAD, &u.input, &around).apply(gas)
        };
        assert_eq!(step(&mut u), gas);
        // E soltar o volante com ele apertado não atira.
        assert_eq!(driven(&mut u), gas);
        // Nem voltar de um menu com ele apertado.
        u.input.hands[1].trigger = 0.0;
        driven(&mut u);
        u.input.hands[1].trigger = 1.0;
        u.now += Duration::from_secs(2);
        assert_eq!(driven(&mut u).buttons, 0);
    }

    #[test]
    fn on_a_bike_a_blade_hits_to_the_side() {
        let hit = |spot, item, to| {
            let mut u = User::new(item);
            u.spot = spot;
            let mut out = u.go(1, to, 160);
            out.extend(u.wait(50));
            assert!(out.iter().all(|o| o.triggers[1].unwrap_or(0) == 0));
            pressed(&out, button::RB)
        };
        const SIDE: [f32; 3] = [0.9, -0.3, 0.4];
        assert!(hit(Spot::DriverCombat, Item::Blade, SIDE));
        assert!(!hit(Spot::DriverCombat, Item::Blade, [0.2, -0.3, 1.0]));
        assert!(!hit(Spot::DriverCombat, Item::Gun, SIDE));
        assert!(!hit(Spot::DriverCombat, Item::Empty, SIDE));
        assert!(!hit(Spot::Driving, Item::Blade, SIDE));
    }

    #[test]
    fn the_injector_only_works_on_the_neck() {
        // Com a arma na outra mão, que não a solta.
        let mut u = User::new(Item::Gun);
        u.go(0, ARM, 400);
        assert!(!pressed(&u.squeeze(0, true), button::UP));
        let out = u.go(0, [0.0, -0.17, 0.05], 300);
        assert!(pressed(&out, button::UP));
        u.squeeze(0, false);
        u.go(0, [-0.3, -0.3, 0.4], 300);
        u.go(0, ARM, 400);
        u.squeeze(0, true);
        u.go(0, [-0.3, -0.3, 0.4], 300);
        assert!(!pressed(&u.squeeze(0, false), button::UP), "desistiu");
    }

    #[test]
    fn each_place_says_what_it_has_for_that_hand() {
        let at = |item, h: usize, to| {
            let mut u = User::new(item);
            u.go(h, to, 200);
            u.frame().body[h]
        };
        let (hip, other_hip) = ([0.22, -0.66, 0.0], [-0.22, -0.66, 0.0]);
        assert_eq!(at(Item::Empty, 1, hip), Some(Has::Grip));
        assert_eq!(at(Item::Empty, 0, hip), None, "a outra mão não saca");
        assert_eq!(at(Item::Empty, 0, BELLY), None);
        assert_eq!(at(Item::Gun, 0, BELLY), Some(Has::Grip), "carregador");
        assert_eq!(
            at(Item::Gun, 0, other_hip),
            None,
            "o coldre é da mão da arma"
        );
        assert_eq!(at(Item::Empty, 1, other_hip), Some(Has::Grip));
        assert_eq!(at(Item::Empty, 0, ARM), Some(Has::Grip), "injetor");
        assert_eq!(at(Item::Empty, 1, KNIFE), Some(Has::Grip));
        assert_eq!(
            at(Item::Gun, 1, KNIFE),
            None,
            "a arma de fogo só passa por ali"
        );
        assert_eq!(at(Item::Empty, 0, [-0.13, 0.0, 0.03]), Some(Has::Temple));
        assert_eq!(at(Item::Empty, 1, FRONT), None);
    }

    #[test]
    fn a_magazine_from_the_belly_reloads() {
        let mut u = User::new(Item::Gun);
        u.go(0, BELLY, 400);
        assert!(!pressed(&u.squeeze(0, true), button::X));
        assert!(pressed(&u.go(0, [0.12, -0.35, 0.4], 400), button::X));
        u.wait(150);
        assert!(!pressed(&u.squeeze(0, true), button::X), "uma vez só");
    }

    const PISTOL: Gun = Gun {
        id: 7,
        kind: Kind::Pistol,
        rounds: Some(5),
        spare: true,
    };
    /// Embaixo do punho e em cima da arma, com ela em [`FRONT`].
    const BASE: [f32; 3] = [0.2, -0.41, 0.38];
    const SLIDE: [f32; 3] = [0.2, -0.23, 0.38];

    fn pistol(rounds: u32) -> User {
        let mut u = User::new(Item::Gun);
        u.gun = Gun {
            rounds: Some(rounds),
            ..PISTOL
        };
        u.input.hands[1].trigger = 1.0;
        u
    }

    /// O gatilho está mudo?
    fn blocked(u: &mut User) -> bool {
        u.frame().triggers[1] == Some(0)
    }

    /// Da barriga ao punho com um carregador novo.
    fn fill(u: &mut User) -> Vec<Out> {
        u.squeeze(0, false);
        u.go(0, BELLY, 400);
        u.squeeze(0, true);
        u.go(0, BASE, 500)
    }

    #[test]
    fn a_pistol_is_reloaded_by_parts() {
        for rounds in [0, 5] {
            let mut u = pistol(rounds);
            assert_eq!(blocked(&mut u), rounds == 0);
            u.go(0, BASE, 300);
            assert!(u.squeeze(0, true).iter().all(|o| !o.support));
            let out = u.go(0, [0.2, -0.6, 0.38], 200);
            assert!(out.iter().any(|o| o.pulse[0] > 0.0) && actions(&out).is_empty());
            assert!(blocked(&mut u), "sem carregador");
            let out = fill(&mut u);
            assert_eq!(actions(&out), [Action::Load(Load::Fill)]);
            assert!(!pressed(&out, button::X) && out[0].by_parts);
            u.gun.rounds = Some(12);
            assert_eq!(blocked(&mut u), rounds == 0, "a vazia pede o ferrolho");
            u.squeeze(0, false);
            u.go(0, SLIDE, 200);
            u.squeeze(0, true);
            u.go(0, [0.2, -0.23, 0.28], 150);
            assert!(!blocked(&mut u));
        }
    }

    #[test]
    fn a_new_magazine_drops_the_old_one() {
        let mut u = pistol(5);
        assert_eq!(actions(&fill(&mut u)), [Action::Load(Load::Fill)]);
        u.gun.rounds = Some(12);
        assert!(!blocked(&mut u));
        // Só fechar a mão na barriga e abrir ali não solta nada.
        u.squeeze(0, false);
        u.go(0, BELLY, 400);
        u.squeeze(0, true);
        u.squeeze(0, false);
        assert!(!blocked(&mut u));
        // Sem balas em lugar nenhum, não há carregador.
        let mut u = pistol(0);
        u.gun.spare = false;
        assert!(actions(&fill(&mut u)).is_empty());
    }

    #[test]
    fn a_pause_or_another_gun_keeps_the_magazine_out() {
        let mut u = pistol(5);
        u.go(0, BASE, 300);
        u.squeeze(0, true);
        u.go(0, [0.2, -0.6, 0.38], 200);
        u.now += Duration::from_secs(5);
        assert!(blocked(&mut u), "intervalo sem leitura");
        u.gun.id = 8;
        assert!(!blocked(&mut u), "outra arma");
        (u.gun, u.item) = (Gun::default(), Item::Empty);
        u.wait(100);
        (u.gun, u.item) = (PISTOL, Item::Gun);
        assert!(blocked(&mut u), "guardada sem carregador");
        u.spot = Spot::Riding;
        u.wait(100);
        u.spot = Spot::OnFoot;
        assert!(!blocked(&mut u), "o veículo não deixa a arma pela metade");
    }

    #[test]
    fn a_left_handed_person_reloads_with_the_right_hand() {
        let mut u = pistol(5);
        u.fit.left_handed = true;
        u.input.hands[0].trigger = 1.0;
        let mirror = |[x, y, z]: [f32; 3]| [-x, y, z];
        u.go(0, mirror(FRONT), 300);
        u.go(1, mirror(BELLY), 400);
        u.squeeze(1, true);
        assert_eq!(
            actions(&u.go(1, mirror(BASE), 500)),
            [Action::Load(Load::Fill)]
        );
    }

    #[test]
    fn a_project_or_the_simple_choice_has_the_reload_as_before() {
        let mut u = pistol(5);
        u.gun.kind = Kind::Simple;
        let out = fill(&mut u);
        assert!(pressed(&out, button::X) && actions(&out).is_empty() && !out[0].by_parts);
        // Desligado por uma regra: nada de recarga pela mão, e o jogo recarrega como sempre.
        let mut u = pistol(0);
        u.moves.rules.gestures[Gesture::Reload as usize] = Choice::Off;
        assert!(!blocked(&mut u) && !u.frame().by_parts);
    }

    #[test]
    fn the_other_hand_steadies_the_gun() {
        let mut u = User::new(Item::Gun);
        u.go(0, [0.15, -0.3, 0.75], 300);
        assert!(u.squeeze(0, true).iter().all(|o| o.support && o.press == 0));
        u.go(0, [-0.4, -0.3, 0.3], 300);
        assert!(!u.frame().support, "soltou a linha da arma");
        assert!(quiet(&u.squeeze(0, false)[1..]));
    }

    #[test]
    fn a_hand_at_the_temple_scans() {
        let mut u = User::new(Item::Gun);
        u.go(0, [-0.13, 0.0, 0.03], 400);
        u.wait(300);
        assert!(u.frame().press == button::LB);
        u.input.hands[1].trigger = 1.0;
        u.input.hands[1].stick = [0.0, -1.0];
        let out = u.frame();
        assert_eq!(out.press, button::LB | button::X | button::DOWN);
        let pad = out.apply(Gamepad {
            right_trigger: 255,
            right: [0, -30000],
            ..Default::default()
        });
        assert_eq!(
            (pad.right_trigger, pad.right),
            (0, [0; 2]),
            "não atira nem agacha"
        );
        u.go(0, [-0.3, -0.4, 0.4], 300);
        assert_eq!(u.frame().press, 0);
    }

    #[test]
    fn swings_attack_once_each_and_slow_hands_do_not() {
        let mut u = User::new(Item::Blade);
        let hits = |outs: &[Out]| {
            let on: Vec<_> = outs.iter().map(|o| o.triggers[1] == Some(255)).collect();
            usize::from(on[0]) + on.windows(2).filter(|w| !w[0] && w[1]).count()
        };
        assert_eq!(hits(&u.go(1, [-0.3, -0.3, 0.4], 900)), 0, "devagar");
        let mut all = Vec::new();
        for _ in 0..3 {
            all.extend(u.go(1, [0.4, -0.3, 0.5], 160));
            all.extend(u.wait(300));
            all.extend(u.go(1, [-0.3, -0.3, 0.4], 160));
            all.extend(u.wait(300));
        }
        assert_eq!(hits(&all), 6);
        u.item = Item::Empty;
        assert_eq!(hits(&u.go(1, [0.4, -0.3, 0.5], 160)), 0);
    }

    #[test]
    fn a_gun_only_hits_forward() {
        let mut u = User::new(Item::Gun);
        assert!(!pressed(
            &u.go(1, [-0.4, -0.3, 0.4], 160),
            Scheme::default().quick_melee()
        ));
        u.go(1, [0.15, -0.3, 0.2], 600);
        assert!(pressed(
            &u.go(1, [0.15, -0.25, 0.7], 130),
            Scheme::default().quick_melee()
        ));
        assert!(
            u.wait(300).iter().all(|o| o.triggers[1].is_none()),
            "não atira"
        );
    }

    /// O que o jogo faz com cada botão, a pé, em cada esquema: copiado de `inputContexts.xml` e `inputUserMappings.xml`.
    fn in_game(scheme: Scheme, bits: u16) -> &'static [&'static str] {
        let alternative = scheme == Scheme::Alternative;
        match bits {
            button::UP => &["UseConsumable"],
            button::X => &["Reload"],
            button::Y => &["SwitchItem"],
            button::RB => &["UseCombatGadget"],
            button::LB if alternative => &["VisionHold", "QuickMelee"],
            button::LB => &["VisionHold"],
            button::R3 if alternative => &["ToggleCrouch"],
            button::R3 => &["QuickMelee"],
            button::B if alternative => &["Dodge"],
            button::B => &["ToggleCrouch", "Dodge"],
            _ => &[],
        }
    }

    #[test]
    fn every_gesture_and_rule_reaches_its_action_in_every_scheme() {
        for scheme in Scheme::ALL {
            let check = |what: &str, done: Do, action: &str| match done {
                Do::Press(Tap::Button(bits), _) => {
                    let does = in_game(scheme, bits);
                    assert!(does.contains(&action), "{scheme:?} {what}: {does:?}");
                    assert!(!does.contains(&"ToggleCrouch"), "{scheme:?} {what}");
                }
                other => panic!("{what} não é um botão: {other:?}"),
            };
            for (gesture, item, action) in [
                (Gesture::Draw, Item::Unknown, "SwitchItem"),
                (Gesture::Throw, Item::Empty, "UseCombatGadget"),
                (Gesture::Heal, Item::Empty, "UseConsumable"),
                (Gesture::Reload, Item::Gun, "Reload"),
                (Gesture::Bash, Item::Gun, "QuickMelee"),
            ] {
                let fired = Fired {
                    gesture,
                    hand: 1,
                    place: None,
                };
                let around = Around {
                    item,
                    spot: Spot::OnFoot,
                    ..Default::default()
                };
                let done = usual(fired, None, &around, scheme);
                check(gesture.name(), done, action);
            }
            for (name, item, action) in [
                ("weapon.draw", Item::Unknown, "SwitchItem"),
                ("weapon.reload", Item::Gun, "Reload"),
                ("grenade.throw", Item::Empty, "UseCombatGadget"),
                ("heal", Item::Empty, "UseConsumable"),
                ("melee.quick", Item::Gun, "QuickMelee"),
            ] {
                let index = ACTIONS.iter().position(|a| *a == name).unwrap();
                check(name, wanted(index, item, scheme).unwrap(), action);
            }
        }
    }

    #[test]
    fn a_blade_across_the_body_blocks() {
        let mut u = User::new(Item::Blade);
        assert!(u.wait(300).iter().all(|o| o.triggers[0].is_none()));
        u.aim(1, Quat::from_yaw(std::f32::consts::FRAC_PI_2));
        u.wait(400);
        assert_eq!(u.frame().triggers[0], Some(255));
        u.aim(1, Quat::IDENTITY);
        assert_eq!(u.frame().triggers[0], None);
    }

    /// Fecha as duas mãos e as leva até ali.
    fn fists_to(item: Item, to: [[f32; 3]; 2], ms: u32) -> (User, Vec<Out>) {
        let mut u = User::new(item);
        for hand in &mut u.input.hands {
            (hand.squeeze, hand.trigger) = (1.0, 1.0);
        }
        let mut out = u.go(0, to[0], 200);
        out.extend(u.go(1, to[1], 200));
        out.extend(u.wait(ms));
        (u, out)
    }

    #[test]
    fn joined_fists_show_and_hide_the_implants() {
        const JOINED: [[f32; 3]; 2] = [[-0.06, -0.35, 0.35], [0.06, -0.35, 0.35]];
        let (mut u, out) = fists_to(Item::Empty, JOINED, 1500);
        assert_eq!(actions(&out), [Action::Arms], "uma vez só");
        assert!(out.iter().any(|o| o.pulse[1] > 0.8));
        // Repetir recolhe, mas só depois de abrir as mãos.
        u.item = Item::Arms;
        assert!(actions(&u.wait(1000)).is_empty());
        for (h, on) in [(0, false), (1, false), (0, true), (1, true)] {
            u.input.hands[h].trigger = f32::from(u8::from(on));
            assert!(actions(&u.squeeze(h, on)).is_empty());
        }
        assert_eq!(actions(&u.wait(600)), [Action::Holster]);
        for item in [Item::Gun, Item::Blade, Item::Unknown] {
            assert!(
                actions(&fists_to(item, JOINED, 900).1).is_empty(),
                "{item:?}"
            );
        }
        let elsewhere = [
            ("separados", [[-0.2, -0.35, 0.35], [0.2, -0.35, 0.35]]),
            (
                "guarda de quem luta",
                [[-0.06, -0.08, 0.3], [0.06, -0.08, 0.3]],
            ),
            (
                "na barriga, para baixo",
                [[-0.06, -0.75, 0.3], [0.06, -0.75, 0.3]],
            ),
            ("de lado", [[0.3, -0.35, 0.35], [0.42, -0.35, 0.35]]),
        ];
        for (what, to) in elsewhere {
            assert!(
                actions(&fists_to(Item::Empty, to, 900).1).is_empty(),
                "{what}"
            );
        }
        // Juntas, mas uma delas aberta ou sem o gatilho.
        for h in [0, 1] {
            for (squeeze, trigger) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0)] {
                let mut u = User::new(Item::Empty);
                u.at = JOINED;
                u.wait(100);
                for hand in &mut u.input.hands {
                    (hand.squeeze, hand.trigger) = (1.0, 1.0);
                }
                let hand = &mut u.input.hands[h];
                (hand.squeeze, hand.trigger) = (squeeze, trigger);
                assert!(actions(&u.wait(900)).is_empty(), "{h} {squeeze} {trigger}");
            }
        }
    }

    #[test]
    fn the_launcher_needs_both_fists_and_the_button() {
        let hold = |item, h: usize, ms| {
            let mut u = User::new(item);
            for hand in &mut u.input.hands {
                (hand.squeeze, hand.trigger) = (1.0, 1.0);
            }
            u.input.hands[h].primary = true;
            let out = u.wait(ms);
            (actions(&out), out.last().unwrap().hide)
        };
        let both = button::A | button::X;
        assert_eq!(hold(Item::Empty, 0, 400), (vec![], both));
        assert_eq!(hold(Item::Empty, 0, 1500), (vec![Action::Launcher], both));
        // O botão da mão da arma já não faz nada, longe da outra.
        assert_eq!(hold(Item::Empty, 1, 1500), (vec![], both));
        assert_eq!(hold(Item::Gun, 0, 900), (vec![], 0));
        for (squeeze, trigger) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0)] {
            let mut u = User::new(Item::Empty);
            let hand = &mut u.input.hands[0];
            (hand.squeeze, hand.trigger, hand.primary) = (1.0, 1.0, true);
            let other = &mut u.input.hands[1];
            (other.squeeze, other.trigger) = (squeeze, trigger);
            assert!(actions(&u.wait(1500)).is_empty(), "{squeeze} {trigger}");
        }
    }

    #[test]
    fn a_pause_forgets_what_was_going_on() {
        let mut u = User::new(Item::Gun);
        u.go(0, [-0.13, -0.36, 0.1], 400);
        u.squeeze(0, true);
        u.now += Duration::from_secs(3);
        u.at[0] = [-0.4, -0.3, 0.3];
        assert!(quiet(&[u.frame()]));
    }
}
