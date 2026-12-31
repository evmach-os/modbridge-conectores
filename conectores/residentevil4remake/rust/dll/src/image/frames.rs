//! O que os quadros gerados precisam de cada imagem do jogo: a câmera, a profundidade e o movimento.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::*};
use std::time::Duration;

use mb_fsr2::Frame;
use mb_loader::filelog::FileLog;
use mb_vr_d3d12::keep::DepthCopies;
use mb_vr_d3d12::stereo::{Depth, Motion, Shot};
use windows::Win32::Graphics::Direct3D12::{
    D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, ID3D12Resource,
};
use windows::core::Interface;

use super::lock;
use super::scene::Camera;

/// Mais do que o motor desenha adiantado.
const KEPT: usize = 6;
const STEP: Duration = Duration::from_millis(10);

static WANTED: AtomicBool = AtomicBool::new(false);
static DEPTHS: DepthCopies = DepthCopies::new();
static MOTIONS: DepthCopies = DepthCopies::of_motion();
static CAMERAS: Mutex<VecDeque<(usize, Camera)>> = Mutex::new(VecDeque::new());
/// O número da última imagem gravada, e o da que está sendo mostrada.
static LAST: AtomicUsize = AtomicUsize::new(0);
static SHOWING: AtomicUsize = AtomicUsize::new(0);

/// Alguém quer quadros entre os do jogo?
pub fn want(on: bool) {
    WANTED.store(on, Release);
}

pub fn wanted() -> bool {
    WANTED.load(Acquire)
}

/// Criar textura demora: nunca na thread de desenho do jogo.
pub fn start(log: &FileLog) -> Result<(), String> {
    let log = log.clone();
    let work = move || {
        let mut on = false;
        loop {
            std::thread::sleep(STEP);
            if !std::mem::replace(&mut on, wanted()) && !on {
                std::thread::sleep(STEP * 20);
                continue;
            }
            for (what, copies) in [("a profundidade", &DEPTHS), ("o movimento", &MOTIONS)] {
                if !on {
                    copies.clear();
                } else if let Err(e) = copies.prepare() {
                    log.line(format!("não guardei {what}: {e}"));
                }
            }
        }
    };
    let thread = std::thread::Builder::new().name("modbridge-quadros".into());
    thread.spawn(work).map(drop).map_err(|e| e.to_string())
}

/// No meio do desenho. `motion`: o da mesma imagem, desde a anterior do mesmo olho.
pub fn keep(f: &Frame<'_>, motion: &ID3D12Resource, camera: &Camera) {
    let number = LAST.fetch_add(1, AcqRel) + 1;
    let mut all = lock(&CAMERAS);
    if all.len() >= KEPT {
        all.pop_front();
    }
    all.push_back((number, *camera));
    drop(all);
    if !wanted() {
        return;
    }
    let [width, height] = f.constants.render;
    let state = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE.0 as u32;
    for (copies, texture) in [(&DEPTHS, f.depth), (&MOTIONS, motion)] {
        let area = [0, 0, width, height];
        // SAFETY: a lista está aberta, e as texturas estão no estado que `Frame` promete.
        unsafe { copies.copy(f.list.as_raw(), texture.as_raw(), state, area, number) };
    }
}

/// O jogo vai mostrar uma imagem: é a última que ele gravou.
pub fn showing() {
    let last = LAST.load(Acquire);
    #[cfg(debug_assertions)]
    STEPS[(last - SHOWING.load(Relaxed)).min(3)].fetch_add(1, Relaxed);
    SHOWING.store(last, Release);
}

/// Quantas imagens gravadas entre uma mostrada e outra. Só pode ser uma.
#[cfg(debug_assertions)]
pub static STEPS: [AtomicUsize; 4] = [const { AtomicUsize::new(0) }; 4];

/// Em quantas a câmera guardada não é a do olho mostrado.
#[cfg(debug_assertions)]
pub static WRONG: AtomicUsize = AtomicUsize::new(0);

#[cfg(debug_assertions)]
pub fn check(shot: Option<&Shot>) {
    if let (Some(Shot::Half { eye, .. }), Some((number, now))) = (shot, camera()) {
        let before = lock(&CAMERAS)
            .iter()
            .find(|(n, _)| n + 1 == number)
            .copied();
        let wrong = now.eye(before.as_ref().map(|(_, c)| c)) != *eye;
        WRONG.fetch_add(usize::from(wrong), Relaxed);
    }
}

fn camera() -> Option<(usize, Camera)> {
    let number = SHOWING.load(Acquire);
    let all = lock(&CAMERAS);
    all.iter().find(|(n, _)| *n == number).copied()
}

/// No monitor, a imagem é uma só, vista da câmera do jogo no mundo dele.
pub fn shot() -> Option<Shot> {
    let (_, camera) = camera()?;
    Some(Shot::Same {
        views: [camera.view; 2],
    })
}

/// Roda no `Present`: sem espera.
pub fn depth() -> Option<Depth> {
    if !wanted() {
        return None;
    }
    let (number, camera) = camera()?;
    let (texture, area) = DEPTHS.of(number)?;
    let motion = MOTIONS.of(number).map(|(texture, area)| Motion {
        texture,
        state: Default::default(),
        area,
        scale: [1.0; 2],
    });
    Some(Depth {
        texture,
        state: Default::default(),
        near: camera.near,
        far: camera.far,
        reversed: true,
        area,
        hands: None,
        camera: Some(camera.view.pose),
        motion,
    })
}
