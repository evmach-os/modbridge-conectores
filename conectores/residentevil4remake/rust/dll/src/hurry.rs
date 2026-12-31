//! A pressa de quem puxou o gatilho com a arma baixa, ou abriu a mão para lançar a granada. O jogo só atira em mira, e gasta 150 ms na animação de erguer (e mais a de baixar, se
//! ela ainda corria). Em VR a mão já está onde a pessoa quer: enquanto há um tiro esperando, essas animações correm mais depressa.

use std::sync::Mutex;

use mb_re_types::db::Db;
use mb_re_types::engine::Object;

use crate::player::Player;

/// Quantas vezes mais depressa. Medido no jogo com a arma baixa: 170 a 450 ms do gatilho ao tiro sem isto, 35 a 42 com 12. Mais que 12 não
/// ganha nada.
const TIMES: f32 = 12.0;

type Get = extern "system-unwind" fn(Object, Object) -> Object;
type Count = extern "system-unwind" fn(Object, Object) -> u32;
type Layer = extern "system-unwind" fn(Object, Object, u32) -> Object;
type Number = extern "system-unwind" fn(Object, Object) -> f32;
type SetNumber = extern "system-unwind" fn(Object, Object, f32);

pub struct Hurry {
    body: Get,
    motion: Get,
    count: Count,
    layer: Layer,
    speed: Number,
    set_speed: SetNumber,
    #[cfg(debug_assertions)]
    says: [Number; 2],
    #[cfg(debug_assertions)]
    ids: [Count; 2],
    /// A velocidade que cada camada tinha.
    was: Mutex<Vec<(u32, f32)>>,
}

impl Hurry {
    pub fn find(types: &Db) -> Result<Self, String> {
        const MOTION: &str = "via.motion.Motion";
        const LAYER: &str = "via.motion.TreeLayer";
        macro_rules! function {
            ($of:expr, $name:literal, $params:expr, $kind:ty) => {{
                let at = types.address($of, $name, &$params)? as usize;
                // SAFETY: o banco diz que ali está esta função; a assinatura é a do motor para ela.
                unsafe { std::mem::transmute::<usize, $kind>(at) }
            }};
        }
        Ok(Self {
            body: function!("chainsaw.CharacterContext", "get_BodyUpdater", [], Get),
            motion: function!("chainsaw.CharacterBodyUpdater", "get_Motion", [], Get),
            count: function!(MOTION, "getLayerCount", [], Count),
            layer: function!(MOTION, "getLayer", ["System.UInt32"], Layer),
            speed: function!(LAYER, "get_Speed", [], Number),
            set_speed: function!(LAYER, "set_Speed", ["System.Single"], SetNumber),
            #[cfg(debug_assertions)]
            says: [
                function!(LAYER, "get_Frame", [], Number),
                function!(LAYER, "get_EndFrame", [], Number),
            ],
            #[cfg(debug_assertions)]
            ids: [
                function!(LAYER, "get_MotionBankID", [], Count),
                function!(LAYER, "get_MotionID", [], Count),
            ],
            was: Mutex::new(Vec::new()),
        })
    }

    /// Uma vez por quadro. `waits` = há um tiro esperando a arma subir, ou uma granada que já devia ter saído.
    pub fn step(&self, player: &Player, waits: bool) {
        let mut was = (self.was.lock()).unwrap_or_else(std::sync::PoisonError::into_inner);
        let times = times();
        if was.is_empty() && (!waits || times <= 1.0) {
            return;
        }
        let c = player.context;
        let some = |o: Object| (!o.is_null()).then_some(o);
        let motion = some((self.body)(c, player.who)).and_then(|b| some((self.motion)(c, b)));
        let Some(motion) = motion else {
            was.clear();
            return;
        };
        let layers = (0..(self.count)(c, motion).min(16))
            .filter_map(|i| Some((i, some((self.layer)(c, motion, i))?)));
        for (i, layer) in layers {
            let now = (self.speed)(c, layer);
            let known = was.iter().position(|(n, _)| *n == i);
            if waits && known.is_none() && now > 0.0 && allowed(i) {
                was.push((i, now));
                (self.set_speed)(c, layer, now * times);
            } else if let Some((_, old)) = known.map(|at| was[at]) {
                // Uma animação nova começa na velocidade dela.
                let ours = (now - old * times).abs() < 0.01;
                if waits && !ours && now > 0.0 {
                    was.retain(|(n, _)| *n != i);
                    was.push((i, now));
                    (self.set_speed)(c, layer, now * times);
                } else if !waits && ours {
                    (self.set_speed)(c, layer, old);
                }
            }
            #[cfg(debug_assertions)]
            if waits && crate::carry::asked("camadas.txt") {
                let [frame, end] = self.says.map(|f| f(c, layer));
                let [bank, id] = self.ids.map(|f| f(c, layer));
                crate::carry::note(format!(
                    "camada {i}: animação {bank}/{id}, {frame:.0} de {end:.0}, velocidade {now}"
                ));
            }
        }
        if !waits {
            was.clear();
        }
    }
}

/// Só para as provas: `mira.txt` com `vel N` e as camadas (`so 1 2`).
#[cfg(debug_assertions)]
fn said(word: &str) -> Option<Vec<f32>> {
    let text = crate::carry::written("mira.txt");
    let mut words = text.split_whitespace().skip_while(|w| *w != word);
    words.next()?;
    Some(words.map_while(|w| w.parse().ok()).collect())
}

fn times() -> f32 {
    #[cfg(debug_assertions)]
    if let Some(n) = said("vel").and_then(|n| n.first().copied()) {
        return n;
    }
    TIMES
}

fn allowed(_layer: u32) -> bool {
    #[cfg(debug_assertions)]
    if let Some(only) = said("so") {
        return only.contains(&(_layer as f32));
    }
    true
}
