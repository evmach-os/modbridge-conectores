//! A luneta da arma na mão: onde está o vidro, para onde o tiro vai e quanto o jogo ampliaria. O zoom do jogo aumentaria a vista
//! inteira; aqui ele só vale dentro do vidro (`mb_vr_d3d12::scope`).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::*};
use std::sync::{Mutex, Once, PoisonError};
use std::time::{Duration, Instant};

use mb_cyberpunk_call::{Arg, Held, Inside};
use mb_cyberpunk_rtti::names::{cname, tweak_id};
use mb_vr::hands::{WORLD, WorldView};
use mb_vr::math::Vec3;
use mb_vr_d3d12::scope::{Scope, Scopes};

/// O vidro de uma luneta a partir da arma, nos eixos do jogo (direita, frente, cima), em metros.
#[derive(Debug, Clone, Copy)]
struct Glass {
    /// Uma peça que só esta luneta tem. A origem de todas é a da arma.
    part: &'static str,
    at: [f32; 3],
    /// Metade da largura, a altura pela largura, e quanto os lados descem: ver [`Scope`].
    radius: f32,
    flat: f32,
    bend: f32,
}

/// Medidos no jogo. Luneta fora da lista: sem ampliação.
const GLASSES: &[Glass] = &[Glass {
    part: "w_att__scope_sniper_01_5183",
    at: [0.0, -0.1125, 0.149],
    radius: 0.0335,
    flat: 0.38,
    bend: 0.66,
}];

/// A arma e o estado dela mudam devagar; o lugar do vidro é lido em todo quadro.
const ARM_EVERY: Duration = Duration::from_millis(100);
/// `gamePSMUpperBodyStates`: mirando.
const AIMING: i64 = 6;
/// Até onde procurar o alvo, em metros. Sem nada no caminho, o tiro vai para lá.
const FAR: f32 = 200.0;
/// Antes disto o raio bateria na própria pessoa.
const CLOSE: f32 = 1.0;
/// Um vidro em teste, pelo console, no lugar do medido, com o zoom.
#[cfg(debug_assertions)]
static TRIED: Mutex<Option<([f32; 6], f32)>> = Mutex::new(None);

static WATCHING: AtomicBool = AtomicBool::new(false);
static SEEN: Scopes = Scopes::new();
static COUNT: AtomicU64 = AtomicU64::new(0);
static SPENT: AtomicU64 = AtomicU64::new(0);
static ERROR: Mutex<String> = Mutex::new(String::new());

/// A arma com que se mira agora.
#[derive(Clone, Copy)]
struct Armed {
    glass: Glass,
    zoom: f32,
}

pub fn watch() -> Result<(), String> {
    static ONCE: Once = Once::new();
    if GLASSES.is_empty() {
        return Ok(());
    }
    mb_cyberpunk_call::turn_on()?;
    ONCE.call_once(|| {
        let (mut asked, mut armed) = (None::<Instant>, None::<Armed>);
        mb_cyberpunk_call::every_frame(move |inside| {
            if !WATCHING.load(Acquire) {
                armed = None;
                return;
            }
            let now = Instant::now();
            if asked.is_none_or(|t| now - t >= ARM_EVERY) {
                asked = Some(now);
                armed = note(arm(inside)).flatten();
            }
            let Some(armed) = &armed else { return };
            if let Some((at, scope)) = note(look(inside, armed)).flatten() {
                SEEN.push(at, scope);
                COUNT.fetch_add(1, Relaxed);
                SPENT.fetch_add(now.elapsed().as_nanos() as u64, Relaxed);
            }
        });
    });
    WATCHING.store(true, SeqCst);
    Ok(())
}

pub fn stop() {
    WATCHING.store(false, SeqCst);
    SEEN.clear();
}

pub fn summary() -> String {
    let count = COUNT.load(Relaxed);
    let each = SPENT.load(Relaxed) as f64 / 1000.0 / count.max(1) as f64;
    let error = ERROR.lock().unwrap_or_else(PoisonError::into_inner);
    format!("luneta: {count} quadros, {each:.0} µs cada; último erro: {error:?}")
}

/// A luneta de quando a imagem foi feita.
pub fn of_image(at: Instant) -> Option<Scope> {
    SEEN.of_image(at)
}

fn note<T>(result: Result<T, String>) -> Option<T> {
    result
        .map_err(|e| *ERROR.lock().unwrap_or_else(PoisonError::into_inner) = e)
        .ok()
}

/// A luneta na mão, se o jogador mira por ela.
fn arm(inside: &Inside) -> Result<Option<Armed>, String> {
    const MISSING: &str = "sem os quadros do jogo";
    let Some(player) = inside.player() else {
        return Ok(None);
    };
    let all = inside.call_global("GetAllBlackboardDefs", &[])?.value()?;
    let fields = inside.get(all.object().ok_or(MISSING)?, "PlayerStateMachine")?;
    let ids = fields.object().ok_or(MISSING)?;
    let boards = inside.system("gameBlackboardSystem")?;
    let id = inside.call(player, "GetEntityID", &[])?.value()?;
    let whose = [Arg::Held(&id), Arg::Held(&fields)];
    let board = inside.call(boards, "GetLocalInstanced", &whose)?.value()?;
    let board = board.object().ok_or(MISSING)?;
    let read = |how: &str, name: &str| {
        let id = inside.get(ids, name)?;
        inside.call(board, how, &[Arg::Held(&id)])?.value()
    };
    if read("GetInt", "UpperBody")?.int() != AIMING {
        return Ok(None);
    }
    let zoom = read("GetFloat", "ZoomLevel")?.float() as f32;
    let held = weapon(inside, player)?;
    let Some(weapon) = held.object() else {
        return Ok(None);
    };
    for glass in GLASSES {
        if component(inside, weapon, glass.part)?.object().is_some() {
            let armed = Armed {
                glass: *glass,
                zoom,
            };
            #[cfg(debug_assertions)]
            let armed = tried(armed);
            return Ok(Some(armed));
        }
    }
    Ok(None)
}

fn component(inside: &Inside, weapon: u64, name: &str) -> Result<Held, String> {
    let name = [Arg::Id(cname(name))];
    inside.call(weapon, "FindComponentByName", &name)?.value()
}

/// O que está na mão direita.
fn weapon(inside: &Inside, player: u64) -> Result<Held, String> {
    let items = inside.system("gameTransactionSystem")?;
    let slot = Arg::Id(tweak_id("AttachmentSlots.WeaponRight"));
    let ask = [Arg::Object(player), slot];
    inside.call(items, "GetItemInSlot", &ask)?.value()
}

/// O vidro e o alvo deste quadro, no espaço do headset, e quando a cabeça dele foi lida.
fn look(inside: &Inside, armed: &Armed) -> Result<Option<(Instant, Scope)>, String> {
    let axes = mb_cyberpunk_hands::axes();
    let (Some(view), Some(aim)) = (WORLD.read(), mb_cyberpunk_hands::aim_hook::aim()) else {
        return Ok(None);
    };
    let turn = |v| {
        let v = view.camera.rotation.rotate(v);
        [v.x, v.y, v.z]
    };
    let [ahead, up] = [Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 0.0, 1.0)].map(turn);
    let Some(at) = mb_cyberpunk_camera::read_of(ahead, up) else {
        return Ok(None);
    };
    let Some(player) = inside.player() else {
        return Ok(None);
    };
    let held = weapon(inside, player)?;
    let Some(weapon) = held.object() else {
        return Ok(None);
    };
    let part = component(inside, weapon, armed.glass.part)?;
    let part = part.object().ok_or("a arma não mostra a luneta")?;
    let place = inside.call(part, "GetLocalToWorld", &[])?.value()?.floats();
    let glass = placed(&place, armed.glass.at).ok_or("a luneta não tem lugar")?;
    let shot = view.place(aim, &axes);
    let from = shot.position;
    let along = |metres| from + shot.rotation.rotate(Vec3::new(0.0, metres, 0.0));
    let target = hit(inside, along(CLOSE), along(FAR))?.unwrap_or(along(FAR));
    let scope = Scope {
        glass: view.seen(glass, &axes),
        radius: armed.glass.radius,
        flat: armed.glass.flat,
        bend: armed.glass.bend,
        target: view.seen(target, &axes),
        far: view.seen(along(FAR), &axes),
        zoom: armed.zoom,
    };
    Ok(Some((at, scope)))
}

/// Um ponto da peça no mundo, pela matriz dela (uma linha por eixo, e a posição na última).
fn placed(matrix: &[f32], [x, y, z]: [f32; 3]) -> Option<Vec3> {
    let row = |i: usize| Vec3::new(matrix[i], matrix[i + 1], matrix[i + 2]);
    let valid = matrix.len() == 16 && matrix.iter().all(|v| v.is_finite());
    valid.then(|| row(0) * x + row(4) * y + row(8) * z + row(12))
}

/// O que há no caminho do tiro.
fn hit(inside: &Inside, from: Vec3, to: Vec3) -> Result<Option<Vec3>, String> {
    let point = |p: Vec3| {
        let [x, y, z] = [p.x, p.y, p.z].map(|v| Arg::Float(v.into()));
        inside.structure(
            "Vector4",
            &[("X", x), ("Y", y), ("Z", z), ("W", Arg::Float(1.0))],
        )
    };
    let (from, to) = (point(from)?, point(to)?);
    let space = inside.system("gameSpatialQueriesSystem")?;
    let ask = [Arg::Held(&from), Arg::Held(&to), Arg::Text("Bullet logic")];
    let reply = inside.call(space, "SyncRaycastByQueryPreset", &ask)?;
    if !reply.value.as_ref().is_some_and(Held::is_true) {
        return Ok(None);
    }
    let trace = reply.outs.first().ok_or("o raio não devolveu o ponto")?;
    let at = inside.field(trace, "position")?.floats();
    Ok(match at[..] {
        [x, y, z, ..] => Some(Vec3::new(x, y, z)),
        _ => None,
    })
}

#[cfg(debug_assertions)]
fn tried(armed: Armed) -> Armed {
    let Some(([x, y, z, radius, flat, bend], zoom)) =
        *TRIED.lock().unwrap_or_else(PoisonError::into_inner)
    else {
        return armed;
    };
    let glass = Glass {
        at: [x, y, z],
        radius,
        flat,
        bend,
        ..armed.glass
    };
    Armed { glass, zoom }
}

/// Para medir um vidro. `x y z meia-largura altura/largura descida zoom` troca o vidro; sem números, volta ao medido. Responde onde a arma está para o
/// headset (direita, cima, trás), com os eixos dela, e a luneta mais nova.
#[cfg(debug_assertions)]
pub fn console(inside: &Inside, numbers: &str) -> Result<String, String> {
    let n: Vec<f32> = numbers
        .split_whitespace()
        .filter_map(|w| w.parse().ok())
        .collect();
    *TRIED.lock().unwrap_or_else(PoisonError::into_inner) = match n[..] {
        [x, y, z, radius, flat, bend, zoom] => Some(([x, y, z, radius, flat, bend], zoom)),
        _ => None,
    };
    let view = WORLD.read().ok_or("a câmera não segue a cabeça")?;
    let held = weapon(inside, inside.player().ok_or("sem jogador")?)?;
    let part = component(inside, held.object().ok_or("sem arma")?, "Receiver")?;
    let part = part.object().ok_or("a arma não tem corpo")?;
    let place = inside.call(part, "GetLocalToWorld", &[])?.value()?.floats();
    let axes = mb_cyberpunk_hands::axes();
    let own = WorldView {
        head: Default::default(),
        ..view
    };
    let at = |p| placed(&place, p).map(|p| own.seen(p, &axes));
    let root = at([0.0; 3]).ok_or("a arma não tem lugar")?;
    let [x, y, z] =
        [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].map(|p| at(p).map(|p| p - root));
    let last = SEEN.newest().map(|(t, scope)| (t.elapsed(), scope));
    Ok(format!(
        "arma {root:?}\neixos {x:?} {y:?} {z:?}\ncabeça {:?}\nluneta {last:?}\n{}",
        view.head,
        summary()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_matriz_da_peca() {
        let m = [
            0.0, 1.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 10.0, 20.0, 30.0, 1.0,
        ];
        let p = placed(&m, [0.1, 0.2, 0.3]).unwrap();
        assert!((p - Vec3::new(9.8, 20.1, 30.3)).length() < 1e-4);
        assert!(placed(&m[..12], [0.0; 3]).is_none());
    }
}
