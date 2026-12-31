//! Só para as provas: o que há na linha do cano quando se atira, e onde a bala bate. Vai para o `pedidos.txt`.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::*};

use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::object::{Four, Slot, function, some};
use mb_re_types::virtuals;
use mb_vr::math::Vec3;

use crate::carry::note;

type Get = extern "system-unwind" fn(Object, Object) -> Object;
type GetFour = extern "system-unwind" fn(*mut Four, Object, Object) -> *mut Four;
type OnBody = extern "system-unwind" fn(Object, Object, Object) -> usize;
type OnWall = extern "system-unwind" fn(Object, Object) -> usize;

struct Tools {
    /// As balas prontas de quem dispara.
    ready: Slot,
    object: Get,
    transform: Get,
    position: GetFour,
    slots: [i16; 2],
}

static TOOLS: OnceLock<Tools> = OnceLock::new();
static BODY: AtomicUsize = AtomicUsize::new(0);
static WALL: AtomicUsize = AtomicUsize::new(0);

static NEAR: AtomicBool = AtomicBool::new(false);

/// Passou a haver, ou deixou de haver, uma parede entre a mão e a boca do cano.
pub fn near(wall: bool) {
    if NEAR.swap(wall, Relaxed) != wall {
        note(format!("parede entre a mão e o cano: {wall}"));
    }
}

pub fn find(types: &Db) -> Result<(), String> {
    const SHELL: &str = "chainsaw.BulletShell";
    let methods = types.methods(types.find(SHELL).ok_or("não achei a bala")?);
    let slot = |name: &str| {
        let found = methods.iter().find(|m| m.name == name && m.slot >= 0);
        found
            .map(|m| m.slot)
            .ok_or_else(|| format!("não achei {name}"))
    };
    let slots = [slot("attackHitEvent")?, slot("lateTerrainHitEvent")?];
    let ready = Slot::of(types, "chainsaw.BulletShellGenerator", "ShellBuf")?;
    // SAFETY: as assinaturas são as que o banco diz; o vetor volta pelo endereço.
    let (object, transform, position) = unsafe {
        (
            function(types, "via.Component", "get_GameObject", &[])?,
            function(types, "via.GameObject", "get_Transform", &[])?,
            function(types, "via.Transform", "get_Position", &[])?,
        )
    };
    let tools = Tools {
        object,
        transform,
        position,
        ready,
        slots,
    };
    _ = TOOLS.set(tools);
    Ok(())
}

fn place(context: Object, shell: Object) -> Option<[f32; 4]> {
    let tools = TOOLS.get()?;
    let transform = some((tools.object)(context, shell))?;
    let transform = some((tools.transform)(context, transform))?;
    let mut at = Four::default();
    (tools.position)(&mut at, context, transform);
    Some(at.0)
}

extern "system-unwind" fn on_body(context: Object, shell: Object, damage: Object) -> usize {
    note(format!("bala no corpo {:?}", place(context, shell)));
    // SAFETY: gravado antes de esta função entrar na tabela, com o que estava nela.
    let original = unsafe { std::mem::transmute::<usize, OnBody>(BODY.load(Acquire)) };
    original(context, shell, damage)
}

extern "system-unwind" fn on_wall(context: Object, shell: Object) -> usize {
    note(format!("bala no cenário {:?}", place(context, shell)));
    // SAFETY: a mesma de cima.
    let original = unsafe { std::mem::transmute::<usize, OnWall>(WALL.load(Acquire)) };
    original(context, shell)
}

/// Um tiro vai sair pela linha do cano.
pub fn fired(shells: Object, barrel: Option<(Four, Four)>) {
    let Some(tools) = TOOLS.get() else {
        return;
    };
    let shown = *crate::laser::SHOWN.lock().unwrap();
    let from = barrel.map(|(Four([x, y, z, _]), _)| Vec3::new(x, y, z));
    let far = shown.zip(from).map(|(at, from)| at.distance(from));
    note(format!("parede na linha {far:?}"));
    note(format!("ponto em {:?}", shown.map(|p| [p.x, p.y, p.z])));
    let ready = tools.ready.get(shells);
    let ready = ready.map(mb_re_types::list::array).unwrap_or_default();
    let shell = ready.into_iter().find(|s| !s.is_null());
    note(format!("bala pronta: {}", shell.is_some()));
    let Some(shell) = shell.filter(|_| BODY.load(Acquire) == 0) else {
        return;
    };
    let ours = [
        (tools.slots[0], &BODY, on_body as OnBody as usize),
        (tools.slots[1], &WALL, on_wall as OnWall as usize),
    ];
    for (slot, before, new) in ours {
        if let Some((at, original)) = virtuals::entry(shell, slot) {
            before.store(original as usize, Release);
            // SAFETY: o banco diz que estes são os números delas, e as nossas têm as mesmas assinaturas; a DLL nunca é descarregada.
            _ = unsafe { virtuals::replace(at, new) };
        }
    }
}
