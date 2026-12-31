//! O laser da arma na mão: aparece quando a pessoa o liga (`comfort.laser`) ou quando comprou o acessório no jogo. O do jogo iria dos
//! olhos para o meio da tela; o nosso corre pela mira da arma que ela segura. Quem desenha o ponto é o `mb-vr-d3d12`.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::*};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Instant;

use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::object::{Four, Maybe, function};
use mb_re_types::virtuals;
use mb_vr::hands::WorldView;
use mb_vr::math::Vec3;
use mb_vr_d3d12::scope::Spots;
use mb_vr_hands::aim::Ray;

use crate::camera::AXES;
use crate::ray::{self, Rays};

const GUN: &str = "chainsaw.Gun";
/// Até onde o jogo procura, em metros.
const FAR: f32 = 50.0;

type Is = extern "system-unwind" fn(Object, Object) -> bool;
type Do = extern "system-unwind" fn(Object, Object);
type GetFour = extern "system-unwind" fn(*mut Four, Object, Object) -> *mut Four;
type SetFour = extern "system-unwind" fn(Object, Object, *const Four);
type SetMaybe = extern "system-unwind" fn(Object, Object, *const Maybe);

/// A pessoa quer o ponto em toda arma.
static WANTED: AtomicBool = AtomicBool::new(false);
/// A arma (`chainsaw.Gun`) na mão da pessoa. Zero = nenhuma.
static ON: AtomicUsize = AtomicUsize::new(0);
/// A linha da mira: de onde, para onde e a que distância bate (`None` fora = ainda sem resposta; dentro = nada na frente).
#[derive(Debug, Clone, Copy)]
struct Line {
    from: Vec3,
    way: Vec3,
    hit: Option<Option<f32>>,
}

static LINE: Mutex<Option<Line>> = Mutex::new(None);
/// A que distância do cano o raio bateu por último (`f32`).
static DEPTH: AtomicU32 = AtomicU32::new(0);
/// O que estava na tabela.
static ENABLED: AtomicUsize = AtomicUsize::new(0);
static UPDATE: AtomicUsize = AtomicUsize::new(0);
/// Só para as provas: o ponto no mundo do jogo.
#[cfg(debug_assertions)]
pub static SHOWN: Mutex<Option<Vec3>> = Mutex::new(None);
/// Onde o ponto estava em cada quadro.
static SPOTS: Spots = Spots::new();
static ASK: OnceLock<Ask> = OnceLock::new();

#[derive(Clone, Copy)]
struct Ask {
    tip: GetFour,
    set_tip: SetFour,
    hit: Is,
    aim_at: SetMaybe,
}

pub fn wanted(on: bool) {
    WANTED.store(on, Relaxed);
}

/// Só para as provas: a boca do cano, para onde a mira aponta e onde ela bate.
#[cfg(debug_assertions)]
pub static MUZZLE: Mutex<String> = Mutex::new(String::new());

/// O ponto de quando a imagem foi feita. Para [`mb_vr_d3d12::Options::image_spot`].
pub fn of_image(at: Instant) -> Option<Vec3> {
    SPOTS.of_image(at)
}

/// A distância, pela linha do cano, do lugar em que o raio do jogo bateu. O raio parte dos olhos: pedindo o ponto da vez anterior, em um
/// ou dois quadros os dois se encontram.
fn depth(from: Vec3, way: Vec3, tip: Option<Vec3>) -> f32 {
    let along = tip.map(|tip| (tip - from).dot(way));
    along.map_or(FAR, |d| d.clamp(0.1, FAR))
}

/// O raio do jogo parte dos olhos, e pode passar ao lado de um armário e bater no fundo da sala. O nosso sai do cano, e é ele que vale:
/// `ours` é `None` enquanto não dá para perguntar, e `Some(None)` quando não há nada na frente.
fn shown(game: f32, ours: Option<Option<f32>>) -> Option<f32> {
    match ours {
        Some(hit) => Some(hit.unwrap_or(FAR)),
        None => Some(game).filter(|d| *d > 0.0),
    }
}

extern "system-unwind" fn enabled(context: Object, gun: Object) -> bool {
    // SAFETY: gravado antes de esta função entrar na tabela, com o que estava nela.
    let original = unsafe { std::mem::transmute::<usize, Is>(ENABLED.load(Acquire)) };
    // O filtro da bala só existe depois de o jogo procurar um laser uma vez: até lá ele procura o desta arma.
    let first = !ray::known() && gun.addr() == ON.load(Relaxed);
    first || original(context, gun)
}

/// A pessoa comprou o laser do jogo para esta arma?
fn bought(context: Object, gun: Object) -> bool {
    let original = ENABLED.load(Acquire);
    // SAFETY: a mesma de cima.
    original != 0 && unsafe { std::mem::transmute::<usize, Is>(original) }(context, gun)
}

extern "system-unwind" fn update(context: Object, gun: Object) {
    // SAFETY: a mesma de cima.
    let original = unsafe { std::mem::transmute::<usize, Do>(UPDATE.load(Acquire)) };
    let line = *LINE.lock().unwrap_or_else(PoisonError::into_inner);
    let ours = line.filter(|_| gun.addr() == ON.load(Relaxed));
    let Some((Line { from, way, .. }, ask)) = ours.zip(ASK.get()) else {
        return original(context, gun);
    };
    let point = |d: f32| {
        let p = from + way * d;
        Four([p.x, p.y, p.z, 0.0])
    };
    let last = f32::from_bits(DEPTH.load(Relaxed));
    let last = if last > 0.0 { last } else { FAR };
    (ask.aim_at)(context, gun, &Maybe::from(Some(point(last))));
    original(context, gun);
    let tip = (ask.hit)(context, gun).then(|| {
        let mut tip = Four::default();
        (ask.tip)(&mut tip, context, gun);
        Vec3::new(tip.0[0], tip.0[1], tip.0[2])
    });
    let now = depth(from, way, tip);
    DEPTH.store(now.to_bits(), Relaxed);
    (ask.set_tip)(context, gun, &point(now));
}

pub struct Laser {
    /// Os números de `get_EnableLaserSight` e `updateLaserSightTip` na tabela da classe das armas.
    slots: [i16; 2],
    ask: Ask,
    rays: Rays,
}

impl Laser {
    pub fn find(types: &Db) -> Result<Self, String> {
        let gun = types.find(GUN).ok_or("não achei a arma")?;
        let methods = types.methods(gun);
        let slot = |name: &str| {
            (methods.iter())
                .find(|m| m.name == name && m.slot >= 0)
                .map(|m| m.slot)
                .ok_or_else(|| format!("não achei {name}"))
        };
        // SAFETY: as assinaturas são as que o banco diz; vetores vão e voltam pelo endereço.
        let ask = unsafe {
            Ask {
                tip: function(types, GUN, "get_LaserSightTipPosition", &[])?,
                set_tip: function(types, GUN, "set_LaserSightTipPosition", &["via.vec3"])?,
                hit: function(types, GUN, "get_IsHit", &[])?,
                aim_at: function(types, GUN, "set_RequestAimPosition", &[])?,
            }
        };
        Ok(Self {
            slots: [slot("get_EnableLaserSight")?, slot("updateLaserSightTip")?],
            ask,
            rays: Rays::find(types)?,
        })
    }

    /// Há, entre a mão e a boca do cano desta arma, uma parede que para a bala?
    pub fn wall(&self, context: Object, gun: Object, hand: Vec3, muzzle: Vec3) -> bool {
        let with = self.rays.filters(context, gun);
        with.is_some_and(|f| self.rays.scenery(context, &f, hand, muzzle).is_some())
    }

    /// Neste quadro, a pessoa mira por `line`. Devolve onde a mira bate; `None` enquanto não dá para perguntar.
    pub fn aim(&self, context: Object, gun: Object, line: Ray) -> Option<Vec3> {
        let (from, way) = (line.position, line.forward);
        let with = self.rays.filters(context, gun);
        let hit = with.map(|f| self.rays.depth(context, &f, from, from + way * FAR));
        // As provas medem onde a mira bate, também na arma com luneta e com o ponto desligado.
        #[cfg(debug_assertions)]
        {
            let far = hit.map(|far| from + way * far.unwrap_or(FAR));
            *SHOWN.lock().unwrap_or_else(PoisonError::into_inner) = far;
        }
        *LINE.lock().unwrap_or_else(PoisonError::into_inner) = Some(Line { from, way, hit });
        hit.map(|far| from + way * far.unwrap_or(FAR))
    }

    /// Nenhuma arma na mão.
    pub fn rest(&self) {
        ON.store(0, Relaxed);
        DEPTH.store(0, Relaxed);
        SPOTS.clear();
    }

    /// Uma vez por quadro: a arma que está na mão, se é para ela ter laser.
    pub fn step(&self, context: Object, gun: Option<(Object, &WorldView)>) {
        let Some((gun, view)) = gun else {
            return self.rest();
        };
        if ASK.get().is_none() {
            _ = ASK.set(self.ask);
            let ours = [
                (self.slots[0], &ENABLED, enabled as Is as usize),
                (self.slots[1], &UPDATE, update as Do as usize),
            ];
            for (slot, before, new) in ours {
                let Some((at, original)) = virtuals::entry(gun, slot) else {
                    continue;
                };
                before.store(original as usize, Release);
                // SAFETY: o banco diz que estes são os números delas, e as nossas têm as mesmas assinaturas; a DLL nunca é descarregada.
                _ = unsafe { virtuals::replace(at, new) };
            }
        }
        ON.store(gun.addr(), Relaxed);
        // A distância é a do quadro anterior; a linha, a deste: o ponto não fica para trás da mão.
        let line = *LINE.lock().unwrap_or_else(PoisonError::into_inner);
        let far = f32::from_bits(DEPTH.load(Relaxed));
        let Some(Line { from, way, hit }) = line else {
            return;
        };
        let hidden = !WANTED.load(Relaxed) && !bought(context, gun);
        if hidden {
            return SPOTS.clear();
        }
        if let Some(far) = shown(far, hit) {
            SPOTS.push(Instant::now(), view.seen(from + way * far, &AXES));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ray_from_the_eyes_meets_the_barrel() {
        // Uma parede a 4 m; o cano, 15 cm abaixo e 10 cm ao lado dos olhos, aponta um pouco para dentro.
        let (eyes, from) = (Vec3::new(0.0, 1.7, 0.0), Vec3::new(0.1, 1.55, -0.5));
        let way = Vec3::new(-0.1, 0.05, -1.0).normalized().unwrap();
        let mut far = FAR;
        for _ in 0..3 {
            let to = from + way * far - eyes;
            let tip = eyes + to * (-4.0 / to.z);
            far = depth(from, way, Some(tip));
        }
        let end = from + way * far;
        assert!((end.z + 4.0).abs() < 0.01, "{end:?}");
        assert_eq!(depth(from, way, None), FAR);
    }

    #[test]
    fn the_spot_is_where_the_barrel_points_and_not_the_eyes() {
        assert_eq!(shown(4.2, Some(Some(3.2))), Some(3.2), "o armário");
        assert_eq!(shown(2.0, Some(Some(9.0))), Some(9.0), "um galho nos olhos");
        assert_eq!(shown(2.0, Some(None)), Some(FAR), "o céu");
        assert_eq!(shown(4.2, None), Some(4.2), "ainda sem o nosso");
        assert_eq!(shown(0.0, None), None);
    }
}
