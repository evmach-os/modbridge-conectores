//! # mb-cyberpunk-hands
//!
//! As mãos do usuário no Cyberpunk 2077.
//!
//! ```text
//!  mb_vr::hands::HANDS ─► [pad: vira um controle] ─► onde o jogo lê o controle 0
//!  mb_vr::hands::WORLD + mão direita ─► [aim: muda o raio] ─► onde o tiro do jogador acerta
//!  mb_vr::hands::RUMBLE ◄───────────────────────── onde o som do jogo faz o controle 0 vibrar
//! ```
//!
//! - [`turn_on`] e [`turn_off`] são a entrada da DLL. Desligado, não há nada trocado no jogo.
//! - [`pad`]: que botão vira o quê, sem nada do Windows;
//! - [`aim`]: o tiro sai pela mão direita;
//! - [`arm`]: os braços e a arma vão até as mãos;
//! - [`moves`]: o que cada movimento de `mb-vr-hands` (coldres, golpes, dedos) faz neste jogo;
//! - [`rules`]: os gestos que os projetos mudam e criam (`vr.rules`);
//! - [`layout`]: endereços e a conferência do código antes de ligar.
//!
//! Um controle de verdade continua valendo ao mesmo tempo; teclado e mouse nem passam por aqui. Só este processo vê o
//! controle: não há driver nem programa de fora.
//!
//! Como foi achado: `conectores/cyberpunk2077/docs/rtti-notes.md`, §11. Código próprio, sem RED4ext, redscript nem Cyber Engine
//! Tweaks.

#[cfg(all(windows, target_arch = "x86_64"))]
pub mod act;
pub mod aim;
#[cfg(all(windows, target_arch = "x86_64"))]
pub mod aim_hook;
#[cfg(all(windows, target_arch = "x86_64"))]
pub mod arm_hook;
#[cfg(all(windows, target_arch = "x86_64"))]
pub mod game;
#[cfg(all(windows, target_arch = "x86_64"))]
pub mod hook;
pub mod layout;
pub mod loose;
pub mod moves;
pub mod pad;
pub mod person;
#[cfg(all(windows, target_arch = "x86_64"))]
pub mod places;
#[cfg(all(windows, debug_assertions))]
pub mod record;
pub mod rules;
pub mod stowed;
pub mod weapons;
mod wheel;
pub mod worn;

pub use mb_vr_hands::{arm, body, fingers, hand, holster, torso};

#[cfg(all(windows, target_arch = "x86_64"))]
pub use combined::{summary, turn_off, turn_on};

/// Que laterais agora servem para pegar algo. O aperto que começar com `true` não vira LB nem RB, não conta para "os dois
/// laterais" nem para os outros movimentos, até a mão abrir. Um aperto que já era LB ou RB continua sendo até soltar.
///
/// Falso por padrão e ao desligar. Sem trava: pode ser chamada da thread do jogo.
pub fn claim(hands: [bool; 2]) {
    pad::REQUESTS.claim(hands);
}

/// O usuário está num veículo, fora de cena: a cabeça dele olha em volta, mesmo com o olhar do jogo preso ao carro.
#[cfg(all(windows, target_arch = "x86_64"))]
pub fn looking_from_vehicle() -> bool {
    act::looking()
}

/// Que mãos (esquerda, direita) seguram uma arma, o volante ou o guidão, ou carregam alguém.
#[cfg(all(windows, target_arch = "x86_64"))]
pub fn holding() -> [bool; 2] {
    let [left, right] = act::holding(
        act::item(),
        act::spot(),
        act::supported(),
        act::fit().left_handed,
    );
    let wheel = act::steering();
    [left || wheel[0], right || wheel[1]]
}

/// O mesmo que [`claim`], para os gatilhos: o aperto que começar com `true` não chega ao jogo nem aos movimentos até ser
/// solto, mesmo que o pedido acabe antes. Um aperto que já vinha continua valendo. As mãos são as de verdade, também no modo
/// canhoto.
///
/// Falso por padrão e ao desligar. Sem trava: pode ser chamada da thread do jogo.
pub fn claim_triggers(hands: [bool; 2]) {
    pad::REQUESTS.claim_triggers(hands);
}

/// A ponta dos indicadores (esquerdo, direito) desenhados no jogo, no mundo dele, e se cada um está esticado. `None` = a mão
/// não está livre (segura algo, ou o jogo a comanda), ou o headset não a vê.
///
/// "Esticado" tem folga: não oscila com um sensor de toque que falha por um quadro.
#[cfg(all(windows, target_arch = "x86_64"))]
pub fn index_tips() -> [Option<(mb_vr::math::Vec3, bool)>; 2] {
    arm_hook::index_tips()
}

/// Quem sabe o que está ao alcance de cada mão (esquerda, direita), e quão perto, de 0 a 1: os dedos se preparam. É chamado a cada
/// pose, sem poder esperar. Sem fonte, os dedos só seguem o controle e o corpo.
#[cfg(all(windows, target_arch = "x86_64"))]
pub fn set_near(source: fn() -> [Option<(fingers::Thing, f32)>; 2]) {
    arm_hook::set_near(source);
}

/// Para conferir: onde o pulso de cada mão livre devia estar, onde foi desenhado, e a ponta do indicador.
#[cfg(all(windows, target_arch = "x86_64"))]
pub fn reaches() -> [Option<arm_hook::Reach>; 2] {
    arm_hook::reaches()
}

/// Que mãos livres apontam: indicador esticado, sem tocar o gatilho.
#[cfg(all(windows, target_arch = "x86_64"))]
pub fn pointing() -> [bool; 2] {
    index_tips().map(|tip| tip.is_some_and(|(_, straight)| straight))
}

/// Aperta por 120 ms o botão de usar do jogo (X). Dois pedidos seguidos são dois apertos, com um intervalo solto entre eles.
/// Desligado, ou sem headset, não faz nada. Sem trava: pode ser chamada da thread do jogo.
pub fn use_now() {
    pad::REQUESTS.use_now();
}

/// Como [`use_now`], mas segura o botão por `hold` (de 120 ms a 5 s). `second` = a segunda ação da coisa (Y), como carregar um
/// corpo. Entra na mesma fila, e nenhum movimento das mãos esconde o aperto.
pub fn press_use(second: bool, hold: std::time::Duration) {
    pad::REQUESTS.press_use(second, hold);
}

/// Passa para a resposta de baixo (`true`) ou de cima num diálogo: um toque de 70 ms no direcional, com um intervalo solto
/// entre dois. Guarda até 4. Desligado, ou sem headset, não faz nada. Sem trava: pode ser chamada da thread do jogo.
pub fn choose(down: bool) {
    pad::REQUESTS.choose(down);
}

/// Um toque em A agora, para passar uma tela do jogo que espera um botão. Vale até com o headset fora da cabeça. Desligado, não
/// faz nada. Sem trava: pode ser chamada da thread do jogo.
#[cfg(all(windows, target_arch = "x86_64"))]
pub fn pass_screen() {
    act::tap(pad::button::A);
}

/// O que o jogador dirige: fechar a mão no volante (ou no guidão) passa a virar o veículo no lugar do analógico esquerdo,
/// para os lados. Essa mão não vira LB nem RB e não conta para os outros movimentos. Volante solto = vale o analógico.
///
/// `None` = não dirige: o padrão, e ao desligar. Sem trava: pode ser chamada da thread do jogo.
pub fn driving(kind: Option<mb_gesture::wheel::Kind>) {
    pad::REQUESTS.drive(kind);
}

/// As partes não dependem uma da outra: a falha de uma não desliga as outras.
#[cfg(all(windows, target_arch = "x86_64"))]
mod combined {
    use crate::{aim_hook, arm_hook, game, hook};

    /// Os controles do headset jogam e o tiro sai pela mão direita. O texto diz o que não ligou; repetir não faz mal.
    ///
    /// Pode levar alguns segundos: não chame da thread do jogo.
    pub fn turn_on() -> Result<(), String> {
        all([
            hook::turn_on(),
            aim_hook::turn_on(),
            arm_hook::turn_on(),
            game::turn_on(),
        ])
    }

    /// Desliga tudo e devolve o jogo como estava.
    pub fn turn_off() -> Result<(), String> {
        game::turn_off();
        all([
            Ok(()),
            arm_hook::turn_off(),
            aim_hook::turn_off(),
            hook::turn_off(),
        ])
    }

    /// Contagens desde a última vez que ligou, para o log.
    pub fn summary() -> String {
        [
            hook::summary(),
            aim_hook::summary(),
            arm_hook::summary(),
            game::summary(),
        ]
        .join("; ")
    }

    fn all(parts: [Result<(), String>; 4]) -> Result<(), String> {
        let errors: Vec<_> = parts.into_iter().filter_map(Result::err).collect();
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("; "))
        }
    }
}

/// Eixos do jogo: +X direita, +Z cima, +Y frente, em metros.
pub const fn axes() -> mb_vr::coords::EngineAxes {
    mb_vr::coords::EngineAxes::Z_UP
}
