//! As peças da arma seguem a outra mão da pessoa: o ferrolho, a telha e o tambor andam com ela, e o carregador some da arma enquanto
//! está fora. Que peças do modelo são dele, o jogo diz arma por arma
//! (`WeaponStructureParam._ReloadParts`): é por essa tabela que a animação de recarga dele as mostra e esconde.

use std::sync::{Mutex, PoisonError};

use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::joints::{Joints, Place};
use mb_re_types::list;
use mb_re_types::name::number;
use mb_vr::math::{Pose, Quat, Vec3};
use mb_vr_hands::reload::{Feed, Shown, When};

use crate::arms::{self, Piece};

type Instance = extern "system-unwind" fn(Object) -> Object;
type Get = extern "system-unwind" fn(Object, Object) -> Object;
type ById = extern "system-unwind" fn(Object, Object, i32) -> Object;
type Count = extern "system-unwind" fn(Object, Object) -> u64;
type IsPart = extern "system-unwind" fn(Object, Object, u64) -> bool;
type SetPart = extern "system-unwind" fn(Object, Object, u64, bool);

pub struct Magazine {
    manager: Instance,
    structure: ById,
    parts: Get,
    mesh: Get,
    count: Count,
    is_on: IsPart,
    set_on: SetPart,
    joints: Joints,
    parent: Get,
    /// A arma sem carregador, e as peças que nós escondemos.
    hidden: Mutex<Option<(i32, Vec<u64>)>>,
    #[cfg(debug_assertions)]
    watch: crate::arms::watch::Watch,
}

/// Quantas vezes o caminho de saída: longe da vista, embaixo do chão.
const AWAY: f32 = 200.0;

fn pose(p: Place) -> Pose {
    let ([x, y, z], [a, b, c, d]) = (p.position, p.rotation);
    Pose::new(Vec3::new(x, y, z), Quat::new(a, b, c, d).normalized())
}

fn some(o: Object) -> Option<Object> {
    (!o.is_null()).then_some(o)
}

/// As peças de verdade: dentro do modelo, sem repetir. Um número fora dele mostra que a tabela não é o que pensamos, e nada muda.
fn valid(parts: &[u32], count: u64) -> Vec<u64> {
    let mut all: Vec<u64> = parts.iter().map(|p| u64::from(*p)).collect();
    all.sort_unstable();
    all.dedup();
    // Esconder o modelo inteiro também não é trocar o carregador.
    let fits = all.iter().all(|p| *p < count) && (all.len() as u64) < count;
    if fits { all } else { Vec::new() }
}

impl Magazine {
    pub fn find(types: &Db) -> Result<Self, String> {
        const MANAGER: &str = "chainsaw.EquipmentManager";
        const MESH: &str = "via.render.Mesh";
        macro_rules! function {
            ($of:expr, $name:literal, $params:expr, $kind:ty) => {{
                let at = types.address($of, $name, &$params)? as usize;
                // SAFETY: o banco diz que ali está esta função; a assinatura é a do motor para ela.
                unsafe { std::mem::transmute::<usize, $kind>(at) }
            }};
        }
        Ok(Self {
            manager: function!(MANAGER, "get_Instance", [], Instance),
            structure: function!(
                MANAGER,
                "getWeaponStructureParam",
                ["chainsaw.WeaponID"],
                ById
            ),
            parts: function!("chainsaw.WeaponStructureParam", "get_ReloadParts", [], Get),
            mesh: function!("chainsaw.Arms", "get_Mesh", [], Get),
            count: function!(MESH, "getPartsEnableCount", [], Count),
            is_on: function!(MESH, "getPartsEnable", ["System.UInt64"], IsPart),
            set_on: function!(
                MESH,
                "setPartsEnable",
                ["System.UInt64", "System.Boolean"],
                SetPart
            ),
            joints: Joints::find(types)?,
            parent: function!("via.Joint", "get_Parent", [], Get),
            hidden: Mutex::new(None),
            #[cfg(debug_assertions)]
            watch: crate::arms::watch::Watch::find(types)?,
        })
    }

    /// Só para os testes: que peças do modelo aparecem, quando mudam.
    #[cfg(debug_assertions)]
    fn seen(&self, context: Object, gun: Object, id: i32) -> Option<()> {
        static LAST: Mutex<Vec<u64>> = Mutex::new(Vec::new());
        let mesh = some((self.mesh)(context, gun))?;
        let all = 0..(self.count)(context, mesh);
        let off: Vec<u64> = all.filter(|p| !(self.is_on)(context, mesh, *p)).collect();
        let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
        if *last != off {
            crate::carry::note(format!("peças apagadas de {id}: {off:?}"));
            *last = off;
        }
        Some(())
    }

    /// Uma vez por quadro, com a arma de fogo que está na mão (`chainsaw.Arms` e `via.Transform`) e o número dela. `seen` = a arma
    /// vista da mão da pessoa, nos eixos da mira.
    pub fn step(
        &self,
        context: Object,
        [gun, body]: [Object; 2],
        id: i32,
        shown: Option<Shown>,
        seen: Pose,
    ) {
        let arm = arms::of(id);
        if let Some(arm) = arm {
            let rest = |name: &str| Some(self.rest(context, body, name)?.1.position);
            arms::see(arm, rest, seen);
        }
        let how = arm.map(|a| a.mechanism());
        let magazine = how.is_some_and(|h| h.feed == Feed::Magazine);
        let out = shown.is_some_and(|s| s.magazine >= 1.0) && magazine;
        self.magazine(context, gun, id, out);
        // Ele desce com a mão. Fora da arma some; na que não diz que peças são dele, vai para longe da vista.
        if let Some((piece, shown)) = arm.and_then(|a| a.load).zip(shown)
            && magazine
            && shown.magazine > 0.0
        {
            let hidden = self.hidden.lock().unwrap_or_else(PoisonError::into_inner);
            let alone = hidden.as_ref().is_some_and(|(_, parts)| parts.is_empty());
            let far = if out && alone { AWAY } else { 1.0 };
            self.pull(context, body, &piece, shown.magazine * far);
        }
        let part = arm.and_then(|a| a.action).zip(shown);
        if let Some((piece, shown)) = part {
            // Quando é a pessoa que arma cada tiro, a animação do jogo não o faz por ela.
            let ours = shown.action > 0.0 || how.is_some_and(|h| h.when == When::Shot);
            if ours {
                self.pull(context, body, &piece, shown.action);
            }
        }
    }

    /// Uma junta do modelo e o lugar dela na arma parada, somando as juntas de que ela pende.
    fn rest(&self, context: Object, body: Object, name: &str) -> Option<(Object, Pose)> {
        /// Mais que isto é uma volta sem fim.
        const DEEP: usize = 8;
        let joint = *self.joints.of(context, body, &[number(name)])?.first()?;
        let above = |j: &Object| some((self.parent)(context, *j));
        let all = std::iter::successors(Some(joint), above).take(DEEP);
        let whole = all.fold(Pose::IDENTITY, |below, j| {
            pose(self.joints.rest(context, j)) * below
        });
        Some((joint, whole))
    }

    fn pull(&self, context: Object, body: Object, piece: &Piece, part: f32) -> Option<()> {
        let joint = self.rest(context, body, piece.joint)?.0;
        let to = piece.moved(pose(self.joints.rest(context, joint)), part);
        let (p, q) = (to.position, to.rotation);
        let to = Place {
            position: [p.x, p.y, p.z],
            rotation: [q.x, q.y, q.z, q.w],
        };
        self.joints.set_local(context, joint, &to);
        Some(())
    }

    fn magazine(&self, context: Object, gun: Object, id: i32, out: bool) -> Option<()> {
        let mut hidden = self.hidden.lock().unwrap_or_else(PoisonError::into_inner);
        #[cfg(debug_assertions)]
        {
            self.seen(context, gun, id);
            self.watch.step(context, gun, id);
        }
        let ours = hidden.as_ref().is_some_and(|(of, _)| *of == id);
        if ours == out {
            return Some(());
        }
        let mesh = some((self.mesh)(context, gun))?;
        if ours {
            for part in hidden.take()?.1 {
                (self.set_on)(context, mesh, part, true);
            }
            return Some(());
        }
        let manager = some((self.manager)(context))?;
        let structure = some((self.structure)(context, manager, id))?;
        let parts = list::words(some((self.parts)(context, structure))?);
        let mut parts = valid(&parts, (self.count)(context, mesh));
        // As que o jogo já escondia não são nossas para mostrar depois.
        parts.retain(|p| (self.is_on)(context, mesh, *p));
        #[cfg(debug_assertions)]
        crate::carry::note(format!("carregador de {id}: peças {parts:?}"));
        for part in &parts {
            (self.set_on)(context, mesh, *part, false);
        }
        *hidden = Some((id, parts));
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_parts_the_model_has() {
        assert_eq!(valid(&[3, 1, 3], 8), [1, 3]);
        assert!(valid(&[3, 9], 8).is_empty());
        assert!(valid(&[0, 1], 2).is_empty());
        assert!(valid(&[], 8).is_empty());
    }
}
