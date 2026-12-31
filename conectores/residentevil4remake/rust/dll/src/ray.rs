//! O raio que a bala do jogo faria. O cenário tem paredes que só param quem anda, e folhas que a bala atravessa: para saber onde o tiro
//! cai, a pergunta tem de levar o mesmo filtro que o jogo usa no laser da arma.

use std::sync::atomic::{AtomicPtr, Ordering::*};

use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::list;
use mb_re_types::object::{Four, Slot, function, keep, some};
use mb_vr::math::Vec3;

const CASTS: &str = "chainsaw.CollisionSystem";
const RESULT: &str = "via.physics.CastRayResult";
/// Os dois raios do laser, e a escolha que o jogo faz em cada um: o cenário em que a bala bate, e os corpos.
const SCENERY: (u32, u32) = (0, 0x32);
const BODIES: (u32, u32) = (1, 0x33);
/// Um corpo mais perto que isto da boca do cano é o da própria pessoa.
const OWN: f32 = 0.3;

type Get = extern "system-unwind" fn(Object, Object) -> Object;
type GetStatic = extern "system-unwind" fn(Object) -> Object;
type Count = extern "system-unwind" fn(Object, Object) -> u32;
type Cast =
    extern "system-unwind" fn(Object, Object, *const Four, *const Four, Object, u32) -> Object;
/// O ponto ocupa 64 bytes; o lugar vem no começo.
type Point = extern "system-unwind" fn(*mut [Four; 4], Object, Object, u32) -> *mut [Four; 4];

/// Já dá para perguntar por qualquer arma?
pub fn known() -> bool {
    !KEPT[0].load(Relaxed).is_null()
}

pub struct Rays {
    system: GetStatic,
    cast: Cast,
    count: Count,
    point: Point,
    filter: Get,
    /// Os raios do laser da arma, e os pedidos guardados neles.
    casts: Slot,
    asked: Slot,
    query: Slot,
}

/// Os últimos vistos: a espingarda não tem laser no jogo, e por isso não tem os dela.
static KEPT: [AtomicPtr<std::ffi::c_void>; 2] = [const { AtomicPtr::new(std::ptr::null_mut()) }; 2];

/// Os filtros do laser. Só existem depois de uma arma com laser procurar onde ele cai uma vez.
#[derive(Clone, Copy)]
pub struct Filters {
    scenery: Object,
    bodies: Option<Object>,
}

impl Rays {
    pub fn find(types: &Db) -> Result<Self, String> {
        // SAFETY: as assinaturas são as que o banco diz; vetores vão pelo endereço, e o ponto volta por ele.
        unsafe {
            Ok(Self {
                system: function(types, CASTS, "get_Instance", &[])?,
                cast: function(types, CASTS, "castRayInternal", &[])?,
                count: function(types, RESULT, "get_NumContactPoints", &[])?,
                point: function(types, RESULT, "getContactPoint", &[])?,
                filter: function(types, "via.physics.CastRayQuery", "get_FilterInfo", &[])?,
                casts: Slot::of(types, "chainsaw.Gun", "_CastRays")?,
                asked: Slot::of(types, "chainsaw.AsyncCastRays", "RequestDatas")?,
                query: Slot::of(types, "chainsaw.AsyncCastRay", "Query")?,
            })
        }
    }

    pub fn filters(&self, context: Object, gun: Object) -> Option<Filters> {
        let kept = |i: usize| some(KEPT[i].load(Acquire).cast());
        if let Some(scenery) = kept(0) {
            return Some(Filters {
                scenery,
                bodies: kept(1),
            });
        }
        let asked = list::by_number(self.asked.get(self.casts.get(gun)?)?);
        let of = |key: u32| {
            let (_, ray) = asked.iter().find(|(k, _)| *k == key)?;
            some((self.filter)(context, self.query.get(*ray)?))
        };
        let found = Filters {
            scenery: of(SCENERY.0)?,
            bodies: of(BODIES.0),
        };
        // SAFETY: estamos numa etapa do motor, e os dois acabaram de ser achados.
        let stay = |of: Object| unsafe { keep(of) };
        if let Some(bodies) = found.bodies
            && stay(bodies)
            && stay(found.scenery)
        {
            KEPT[1].store(bodies.cast(), Release);
            KEPT[0].store(found.scenery.cast(), Release);
        }
        Some(found)
    }

    /// Onde a bala bate no cenário, entre os dois pontos.
    pub fn scenery(&self, context: Object, with: &Filters, from: Vec3, to: Vec3) -> Option<Vec3> {
        self.hit(context, with.scenery, SCENERY.1, from, to)
    }

    /// A que distância a bala bate, no cenário ou num corpo.
    pub fn depth(&self, context: Object, with: &Filters, from: Vec3, to: Vec3) -> Option<f32> {
        let far = |at: Vec3| at.distance(from);
        let scenery = self.scenery(context, with, from, to).map(far);
        let body = with.bodies.and_then(|f| {
            let at = self.hit(context, f, BODIES.1, from, to)?;
            Some(far(at)).filter(|d| *d > OWN)
        });
        first(scenery, body)
    }

    fn hit(
        &self,
        context: Object,
        filter: Object,
        choice: u32,
        from: Vec3,
        to: Vec3,
    ) -> Option<Vec3> {
        if !from.is_finite() || !to.is_finite() {
            return None;
        }
        let four = |p: Vec3| Four([p.x, p.y, p.z, 0.0]);
        let system = some((self.system)(context))?;
        let result = (self.cast)(context, system, &four(from), &four(to), filter, choice);
        let result = some(result).filter(|r| (self.count)(context, *r) > 0)?;
        let mut out = [Four::default(); 4];
        (self.point)(&mut out, context, result, 0);
        let [x, y, z, _] = out[0].0;
        Some(Vec3::new(x, y, z)).filter(|p| p.is_finite())
    }
}

fn first(a: Option<f32>, b: Option<f32>) -> Option<f32> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bullet_stops_at_what_comes_first() {
        assert_eq!(first(Some(3.2), Some(2.0)), Some(2.0), "alguém na frente");
        assert_eq!(first(Some(3.2), None), Some(3.2), "só a parede");
        assert_eq!(first(None, Some(2.0)), Some(2.0), "alguém contra o céu");
        assert_eq!(first(None, None), None);
    }
}
