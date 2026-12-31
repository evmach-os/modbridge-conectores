//! O modo de 3D "depth": o jogo desenha uma imagem, do lugar do olho principal e com uma lente que cobre os dois olhos. O outro
//! olho sai dela e da profundidade: ver [`OneEye`].
//!
//! A câmera de cada imagem vem do que o jogo contou ao Streamline sobre aquele quadro.

use std::sync::atomic::{AtomicBool, Ordering::*};
use std::sync::{Mutex, PoisonError};

use mb_cyberpunk_camera as head_camera;
use mb_cyberpunk_hands::places;
use mb_cyberpunk_hud as hud;
use mb_cyberpunk_stereo::{depth, wide};
use mb_vr::head::FOLLOWING;
use mb_vr::hud::{Panel, map_from, marker_map};
use mb_vr::lens::fov_of;
use mb_vr::math::Fov;
use mb_vr_d3d12::Log;
use mb_vr_d3d12::one_eye::{self, Made, OneEye};
use mb_vr_d3d12::stereo::{Depth, Overlay, Place, Shot};
use mb_vr_d3d12::wrist::{Layout, Look, Patch, Slate, Slot, Tap};

use crate::{buffers, hud_layer, menu, scope};

static EYE: OneEye = OneEye::new();
/// O HUD é nosso agora.
static HUD: AtomicBool = AtomicBool::new(false);
/// Ele vem numa textura à parte.
static LAYER: AtomicBool = AtomicBool::new(false);
/// As imagens que chegam agora são as deste modo.
static SHOWING: AtomicBool = AtomicBool::new(false);
pub fn turn_on(log: &Log) -> Result<(), String> {
    EYE.turn_on(&Game(log))
}

pub fn turn_off(log: &Log) {
    if LAYER.swap(false, SeqCst) {
        hud_layer::turn_off(log);
        log.line(menu::summary());
        scope::stop();
        log.line(scope::summary());
    }
    let was_on = EYE.turn_off(&Game(log));
    menu::stop();
    if !was_on {
        return;
    }
    log.line(format!(
        "{}; {}; {}",
        EYE.summary(),
        wide::summary(),
        depth::summary()
    ));
    if let Err(e) = wide::turn_off() {
        log.line(format!("um olho e profundidade: {e}"));
    }
}

/// Roda no `Present`: sem espera.
pub fn shot() -> Option<Shot> {
    EYE.shot(&Game(()))
}

/// O log só existe na thread de controle.
struct Game<L>(L);

impl one_eye::Images for Game<()> {
    fn set_lens(&self, lens: Fov) {
        wide::set_lens(lens);
    }

    fn set_aside(&self, metres: f32) {
        head_camera::set_aside(metres);
    }

    /// Num menu e fora da câmera do jogador (carregamento, cena), a interface fica como o jogo a fez.
    fn placed(&self, lens: Fov, aside: f32, ours: bool) {
        let playing = !FOLLOWING.stopped() && !menu::open();
        let layer = LAYER.load(Acquire);
        SHOWING.store(true, Release);
        hud_layer::take(layer && playing);
        if !HUD.load(Acquire) {
            return;
        }
        let screen = buffers::screen();
        let ours = ours && playing && screen[1] > 0;
        let panel = Panel::new(screen[0] as f32 / screen[1] as f32);
        if layer {
            let map = ours.then(wide::wanted).flatten();
            hud::set_markers(map.map(|wanted| marker_map(wanted, &panel)));
        } else {
            hud::set_single(ours.then(|| (map_from(lens, aside, &panel), screen)));
        }
    }

    fn made(&self) -> Option<Made> {
        let camera = mb_framegen::presenting_camera()?;
        let (head, aside) = head_camera::made_with(camera.forward, camera.up)?;
        let lens = fov_of(&camera.view_to_clip)?;
        Some(Made { head, aside, lens })
    }

    fn has_depth(&self) -> bool {
        buffers::presenting()
    }
}

impl one_eye::Switch for Game<&Log> {
    fn keep_depth(&self) -> bool {
        // Sem ela a imagem ainda serve, igual nos dois olhos.
        buffers::turn_on(true, self.0)
            .map_err(|e| self.0.line(format!("sem a profundidade do jogo: {e}")))
            .is_ok()
    }

    fn drop_depth(&self) {
        buffers::turn_off();
    }

    fn centre(&self) {
        head_camera::set_aside(0.0);
    }

    fn turn_on(&self, lens: Fov) -> Result<(), String> {
        wide::turn_on(lens)?;
        if let Err(e) = menu::watch() {
            self.0
                .line(format!("não sei quando há um menu aberto: {e}"));
        }
        Ok(())
    }
}

/// Tira o HUD da imagem, para ele ir por cima dos dois olhos já prontos. Se não der, ele fica na imagem, na parte que os
/// olhos veem. Só depois de o do modo "full" sair.
pub fn hud_on(log: &Log) {
    match hud::turn_on_single() {
        Ok(()) => HUD.store(true, SeqCst),
        Err(e) => return log.line(e),
    }
    match hud_layer::turn_on(false) {
        Ok(()) => LAYER.store(true, SeqCst),
        Err(e) => log.line(format!("o HUD fica na imagem: {e}")),
    }
}

/// Idem no modo "full": um HUD inteiro por olho, em vez de um em cada metade da imagem. As letras ficam nítidas, e ele não
/// entra nos quadros intermediários. [`turn_off`] desfaz.
pub fn both_hud_on(log: &Log) {
    if let Err(e) = menu::watch() {
        log.line(format!("não sei quando há um menu aberto: {e}"));
    }
    if let Err(e) = scope::watch() {
        log.line(format!("a luneta não amplia: {e}"));
    }
    match hud_layer::turn_on(true) {
        Ok(()) => LAYER.store(true, SeqCst),
        Err(e) => log.line(format!("o HUD fica na imagem: {e}")),
    }
}

/// Devolve os marcadores do mundo. A textura do HUD só sai em [`turn_off`]: até chegar a primeira imagem do outro modo, ainda
/// mostramos as deste.
pub fn hud_off(log: &Log) {
    if HUD.swap(false, SeqCst) {
        hud::set_single(None);
        hud::set_markers(None);
        log.line(hud::summary());
        if let Err(e) = hud::turn_off() {
            log.line(e);
        }
    }
}

/// A imagem que o jogo está mostrando é deste modo?
pub fn showing() -> bool {
    SHOWING.load(Acquire)
}

/// O jogo já mostra imagens do outro modo.
pub fn other_mode() {
    SHOWING.store(false, Release);
    let playing = !FOLLOWING.stopped() && !menu::open();
    hud_layer::take(playing && LAYER.load(Acquire));
}

/// A profundidade da imagem que o jogo está mostrando.
///
/// TODO(fase-11, cyberpunk): partes translúcidas não estão na profundidade, e deixam um contorno no olho reconstruído (cabo de uma
/// pistola). O jogo também marca a cor antes das partículas (0x27) e uma máscara de mudança (0x1D), que podem dizer **onde** elas
/// estão, mas não a que distância: usar a do sólido mais perto acertaria a arma e entortaria a vista por uma janela. Falta
/// ver no jogo o que cada marca contém.
pub fn image_depth() -> Option<Depth> {
    let found = buffers::image_depth();
    if found.is_none() {
        EYE.flat();
    }
    found
}

const fn all(does: &'static str) -> Tap {
    Tap {
        area: [0.0, 0.0, 1.0, 1.0],
        does,
    }
}

/// O lugar de uma das três armas equipadas.
const fn third(i: usize) -> Tap {
    Tap {
        area: [i as f32 / 3.0, 0.0, 1.0 / 3.0, 1.0],
        does: places::TAPS[i],
    }
}

/// O que vai para o pulso. O resto (mira, marcadores, legendas, avisos e dicas de botões) continua na tela.
/// Medido em 2560 x 1440 e em 4128 x 2208, onde o jogo o põe quase nos mesmos lugares.
/// "Atender" fica à esquerda, e "recusar", à direita.
const CALL: &[Tap] = &[
    Tap {
        area: [0.0, 0.0, 0.62, 1.0],
        does: "call.answer",
    },
    Tap {
        area: [0.62, 0.5, 0.38, 0.5],
        does: "call.refuse",
    },
];

static WRIST: [Patch; 8] = [
    // Vida e reflexos.
    Patch {
        name: "life",
        from: [0.034, 0.045, 0.245, 0.068],
        to: [0.037, 0.02, 0.925, 0.137],
        flush: false,
        over: &[],
        taps: &[],
    },
    // Minimapa.
    Patch {
        name: "map",
        from: [0.843, 0.052, 0.124, 0.232],
        to: [0.037, 0.165, 0.505, 0.505],
        flush: false,
        over: &[],
        taps: &[all("map.open")],
    },
    // Arma e munição.
    Patch {
        name: "weapon",
        from: [0.780, 0.850, 0.198, 0.110],
        to: [0.555, 0.165, 0.407, 0.121],
        flush: false,
        over: &[],
        // Tocar numa arma nunca muda o que está na mão.
        taps: &[],
    },
    // Telefone, veículo, itens rápidos.
    Patch {
        name: "items",
        from: [0.018, 0.765, 0.125, 0.195],
        to: [0.555, 0.3, 0.407, 0.34],
        flush: false,
        over: &[],
        taps: &[
            Tap {
                area: [0.0, 0.0, 0.41, 0.24],
                does: "phone.open",
            },
            Tap {
                area: [0.0, 0.24, 0.41, 0.2],
                does: "vehicle.call",
            },
            Tap {
                area: [0.0, 0.44, 0.41, 0.22],
                does: "radio.toggle",
            },
            // A granada ao lado fica de fora: um toque sem querer a lançaria.
            Tap {
                area: [0.43, 0.3, 0.26, 0.6],
                does: "heal",
            },
        ],
    },
    // Missão.
    Patch {
        name: "mission",
        from: [0.720, 0.319, 0.250, 0.130],
        to: [0.037, 0.68, 0.72, 0.2],
        flush: true,
        over: &[],
        taps: &[],
    },
    // As três armas equipadas e onde cada uma está no corpo. O jogo não as mostra juntas: a folha é nossa.
    Patch {
        name: "body",
        from: [0.0; 4],
        to: [0.037, 0.89, 0.925, 0.1],
        flush: false,
        over: &[],
        taps: &[third(0), third(1), third(2)],
    },
    // Chamada.
    Patch {
        name: "call",
        from: [0.02, 0.145, 0.25, 0.155],
        to: [0.037, 0.165, 0.925, 0.307],
        flush: false,
        over: &["map", "weapon", "items"],
        taps: CALL,
    },
    // Serviço novo e mensagem recebida.
    Patch {
        name: "job",
        from: [0.02, 0.435, 0.25, 0.25],
        to: [0.037, 0.675, 0.58, 0.31],
        flush: false,
        over: &["mission", "body"],
        taps: &[all("notice.open")],
    },
];

static ON_HAND: Layout = Layout {
    patches: &WRIST,
    look: Look::Hologram,
    tapped,
    strip: Some(&BODY),
    hidden: hints,
};

/// A pé, as dicas do canto ("Sacar arma", "Agachar") falam de botões que no VR são gestos, e ficam no meio da vista. Ao volante e nos
/// outros lugares elas continuam.
fn hints() -> Option<[f32; 4]> {
    mb_cyberpunk_hands::act::on_foot().then_some([0.80, 0.66, 0.20, 0.18])
}

static BODY: Slate = Slate::new();

/// Uma vez. Desenha as armas do corpo no painel da palma.
pub fn start_body(log: Log) -> std::io::Result<()> {
    BODY.start(log)
}

/// A cada quadro: só faz algo quando uma arma, a mão ou um lugar muda.
fn show_body() {
    static LAST: Mutex<Option<[Option<places::Label>; 3]>> = Mutex::new(None);
    let now = places::panel();
    if LAST
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .replace(now)
        == Some(now)
    {
        return;
    }
    let slot = |l: places::Label| Slot {
        name: l.name.into(),
        count: None,
        on: l.in_hand,
        mark: match l.place {
            "" => "fora do corpo",
            place => place,
        },
    };
    BODY.write_cells(now.map(|l| l.map(slot)).into());
}

/// Na thread de VR: só anota.
fn tapped(does: &'static str) {
    use mb_cyberpunk_reach::world::{answer, ringing};
    match does {
        "call.answer" => answer(false),
        "call.refuse" => answer(true),
        // Segurar o botão do telefone recusaria a chamada.
        "phone.open" if ringing() => answer(false),
        _ if places::tapped(does) => {}
        _ => mb_cyberpunk_hands::hook::perform(does),
    }
}

/// O HUD da imagem que o jogo está mostrando, se ele não está nela.
pub fn image_overlay() -> Option<Overlay> {
    if !LAYER.load(Acquire) {
        return None;
    }
    show_body();
    if !showing() {
        if !mb_cyberpunk_stereo::drawing_both() {
            return None;
        }
        return Some(Overlay {
            texture: hud_layer::halves_of(mb_framegen::presenting_frame()?)?,
            place: Place::EachPanel {
                distance: Panel::DISTANCE,
                width: Panel::WIDTH,
            },
            wrist: Some(&ON_HAND),
        });
    }
    // A altura do painel sai da textura.
    let panel = Panel::new(1.0);
    Some(Overlay {
        texture: hud_layer::hud_of(mb_framegen::presenting_frame()?)?,
        place: Place::Panel {
            distance: panel.distance,
            width: panel.width,
        },
        wrist: Some(&ON_HAND),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_vr_d3d12::wrist::SIZE;

    #[test]
    fn every_tap_is_something_the_game_does() {
        for tap in WRIST.iter().flat_map(|p| p.taps) {
            let ours = ["call.answer", "call.refuse"].contains(&tap.does)
                || places::TAPS.contains(&tap.does);
            assert!(ours || mb_cyberpunk_hands::rules::ACTIONS.contains(&tap.does));
        }
    }

    #[test]
    fn the_pieces_on_the_wrist_keep_their_shape_and_do_not_overlap() {
        for (i, p) in WRIST.iter().enumerate() {
            for [x, y, w, h] in [p.from, p.to] {
                assert!(x >= 0.0 && y >= 0.0 && x + w <= 1.0 && y + h <= 1.0, "{i}");
            }
            // O que é nosso é desenhado na forma do lugar.
            if p.from[2] == 0.0 {
                continue;
            }
            let shape =
                |[_, _, w, h]: [f32; 4], [width, height]: [f32; 2]| w * width / (h * height);
            let stretched = shape(p.to, SIZE) / shape(p.from, [4128.0, 2208.0]);
            assert!((stretched - 1.0).abs() < 0.06, "{i}: {stretched}");
            for name in p.over {
                assert!(WRIST.iter().any(|q| q.name == *name), "{name}");
            }
            for q in &WRIST[i + 1..] {
                let covers = q.over.contains(&p.name);
                for (a, b) in [(p.from, q.from), (p.to, q.to)] {
                    if covers && a == p.to {
                        continue;
                    }
                    let apart = |k: usize| a[k] + a[k + 2] <= b[k] || b[k] + b[k + 2] <= a[k];
                    assert!(apart(0) || apart(1), "{a:?} {b:?}");
                }
            }
        }
    }
}
