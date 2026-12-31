//! A profundidade e os vetores de movimento de cada imagem, como o jogo os entrega ao DLSS. Servem ao modo "depth" e aos
//! quadros entre os do jogo.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::*};
use std::time::{Duration, Instant};

use mb_cyberpunk_stereo::{depth, wide};
use mb_vr::View;
use mb_vr::lens::{fov_of, planes};
use mb_vr::math::{Pose, Vec3};
use mb_vr_d3d12::keep::DepthCopies;
use mb_vr_d3d12::stereo::{Depth, Hands, Motion, Overlay, Place, Shot};
use mb_vr_d3d12::{Log, flat};

use crate::{hud_layer, menu, wish};

/// Depois de desligar ainda chegam imagens feitas antes.
const LINGER: Duration = Duration::from_millis(500);
const STEP: Duration = Duration::from_millis(10);

static ON: AtomicBool = AtomicBool::new(false);
/// A profundidade serve mesmo sem quadros intermediários.
static ALWAYS: AtomicBool = AtomicBool::new(false);
/// Os quadros gerados são para o monitor, sem VR.
static MONITOR: AtomicBool = AtomicBool::new(false);
/// Quantas vezes ligou: a thread das cópias sai quando há outra.
static TURN: AtomicU32 = AtomicU32::new(0);
/// A tela em que o jogo desenha o HUD, em pontos.
static SCREEN: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];
static DEPTHS: DepthCopies = DepthCopies::new();
static MOTIONS: DepthCopies = DepthCopies::of_motion();

pub fn set_on_monitor(on: bool) {
    MONITOR.store(on, SeqCst);
}

pub fn on_monitor() -> bool {
    MONITOR.load(Acquire)
}

/// Quer quadros entre os do jogo quem os ligou no `vr.toml`.
pub fn more_frames() -> bool {
    ON.load(Acquire) && (on_monitor() || wish::more_frames())
}

/// Só recebe os avisos: a fita precisa deles também com a imagem única.
#[cfg(debug_assertions)]
pub fn listen() -> Result<(), String> {
    depth::watch(keep)
}

/// Repetir não faz mal. `always`: ver [`ALWAYS`].
pub fn turn_on(always: bool, log: &Log) -> Result<(), String> {
    ALWAYS.store(always, SeqCst);
    depth::watch(keep)?;
    if ON.swap(true, SeqCst) {
        return Ok(());
    }
    // Criar textura demora: nunca na thread de desenho do jogo.
    let log = log.clone();
    let turn = TURN.fetch_add(1, SeqCst) + 1;
    let worker = move || {
        let mut off = None;
        loop {
            if TURN.load(Acquire) != turn {
                return;
            }
            if ON.load(Acquire) {
                off = None;
            } else if off.get_or_insert_with(Instant::now).elapsed() > LINGER {
                break;
            }
            for (what, copies) in [("a profundidade", &DEPTHS), ("o movimento", &MOTIONS)] {
                if let Err(e) = copies.prepare() {
                    log.line(format!("não guardei {what}: {e}"));
                }
            }
            if let Err(e) = hud_layer::prepare() {
                log.line(format!("não guardei o HUD: {e}"));
            }
            std::thread::sleep(STEP);
        }
        DEPTHS.clear();
        MOTIONS.clear();
    };
    std::thread::Builder::new()
        .name("modbridge-olho".into())
        .spawn(worker)
        .map(drop)
        .map_err(|e| {
            ON.store(false, SeqCst);
            depth::stop();
            e.to_string()
        })
}

pub fn turn_off() {
    ON.store(false, SeqCst);
    depth::stop();
}

pub fn screen() -> [u32; 2] {
    [0, 1].map(|i| SCREEN[i].load(Relaxed))
}

/// No meio do desenho do jogo, logo depois do DLSS.
fn keep(frame: &depth::Frame) {
    #[cfg(debug_assertions)]
    crate::pairing::stall("desenho");
    // SAFETY: o argumento da avaliação em andamento.
    let name = unsafe { mb_framegen::number_of(frame.frame) };
    hud_layer::named(name);
    for (to, v) in SCREEN.iter().zip(frame.output.into_iter().flatten()) {
        to.store(v, Relaxed);
    }
    #[cfg(debug_assertions)]
    if mb_vr_d3d12::tape::is_armed() {
        let jitter = mb_framegen::per_eye::jitter_of(name);
        let text = mb_framegen::camera_of(name).map_or(String::new(), |c| {
            format!("{c:?} tremor {jitter:?} maos {:?}", wide::hands_depth())
        });
        for (what, b) in [("fundo", Some(frame.depth)), ("vetores", frame.motion)] {
            let Some(b) = b else { continue };
            let text = format!("{:?} {text}", b.extent);
            // SAFETY: como em `copy`, abaixo.
            unsafe {
                mb_vr_d3d12::tape::input(what, frame.commands, b.resource, b.state, name, text);
            }
        }
    }
    let more = more_frames();
    if !more && !ALWAYS.load(Acquire) {
        return;
    }
    let copy = |copies: &DepthCopies, b: &depth::Buffer| {
        let [top, left, width, height] = b.extent;
        let area = [left, top, width, height];
        // SAFETY: a lista aberta e a textura que o jogo acabou de passar ao Streamline, no estado que ele informou.
        unsafe { copies.copy(frame.commands, b.resource, b.state, area, name) }
    };
    copy(&DEPTHS, &frame.depth);
    if let Some(motion) = frame.motion.filter(|_| more) {
        copy(&MOTIONS, &motion);
    }
}

/// A imagem que o jogo está mostrando tem profundidade guardada?
pub fn presenting() -> bool {
    mb_framegen::presenting_frame().is_some_and(|f| DEPTHS.of(f).is_some())
}

/// A profundidade e os vetores do quadro `number` estão guardados, ou não fazem falta?
pub fn has(number: usize) -> [bool; 2] {
    let more = more_frames();
    let depth = more || ON.load(Acquire) && ALWAYS.load(Acquire);
    [
        !depth || DEPTHS.of(number).is_some(),
        !more || MOTIONS.of(number).is_some(),
    ]
}

/// Roda no `Present`: sem espera.
pub fn image_depth() -> Option<Depth> {
    let camera = mb_framegen::presenting_camera()?;
    let frame = mb_framegen::presenting_frame()?;
    let (texture, area) = DEPTHS.of(frame)?;
    let (near, far) = planes(&camera.view_to_clip)?;
    // Vetores sem o movimento da câmera pediriam outra conta.
    let motion = (camera.motion)
        .filter(|m| m.with_camera)
        .and_then(|m| Some((m, MOTIONS.of(frame)?)));
    Some(Depth {
        texture,
        state: Default::default(),
        near,
        far,
        reversed: true,
        area,
        hands: wide::hands_depth().map(hands),
        camera: pose(&camera),
        motion: motion.map(|(m, (texture, area))| Motion {
            texture,
            state: Default::default(),
            area,
            scale: m.scale,
        }),
    })
}

fn pose(camera: &mb_framegen::FrameCamera) -> Option<Pose> {
    let [at, forward, up] =
        [camera.position?, camera.forward, camera.up].map(|[x, y, z]| Vec3::new(x, y, z));
    mb_cyberpunk_hands::axes().pose_looking(at, forward, up)
}

/// Sem VR, a imagem é uma só, vista da câmera do jogo no mundo dele.
pub fn monitor_shot() -> Option<Shot> {
    let camera = mb_framegen::presenting_camera()?;
    let view = View {
        pose: pose(&camera)?,
        fov: fov_of(&camera.view_to_clip)?,
    };
    Some(Shot::Same { views: [view; 2] })
}

/// Idem, para o HUD. Ele só sai da imagem do jogo enquanto a nossa saída o põe por cima. Um menu usa a mesma superfície: fica no jogo.
pub fn monitor_hud() -> Option<Overlay> {
    let ours = flat::takes_layer() && !menu::open() && !menu::on_loading_screen();
    hud_layer::take(ours);
    Some(Overlay {
        texture: hud_layer::hud_of(mb_framegen::presenting_frame()?)?,
        place: Place::Image,
        wrist: None,
    })
}

/// `p' = escala * (perto / z) + soma`, ao contrário.
fn hands(h: wide::HandsDepth) -> Hands {
    let slope = 1.0 / (h.scale * h.near);
    Hands {
        beyond: h.offset,
        inverse_metres: [slope, -h.offset * slope],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_conta_das_maos_desfaz_a_do_jogo() {
        let h = wide::HandsDepth {
            scale: 0.1,
            offset: 0.9,
            near: 0.01,
        };
        let p = h.scale * h.near / 0.4 + h.offset;
        let [a, b] = hands(h).inverse_metres;
        assert!((1.0 / (a * p + b) - 0.4).abs() < 1e-3);
    }
}
