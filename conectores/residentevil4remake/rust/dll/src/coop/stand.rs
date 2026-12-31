//! A câmera do jogo ao lado do amigo que a pessoa caída assiste ([`mb_coop::Stand`]). Os móveis de dentro das casas
//! (`InsidePropsDrawController`), a luz de cada lugar (`SetPostEffectZone`) e o ouvido do jogo (`SoundListenerApp`) seguem a câmera dele, e não
//! o corpo de quem joga. O jogo tem a função que a segura num lugar: é a que ele usa quando muda a pessoa de área.

use std::sync::{Mutex, PoisonError};

use mb_coop::Stand;
use mb_loader::memory::{Memory, ProcessMemory};
use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::object::{Slot, function, some};
use mb_re_types::words::Words;
use mb_vr::math::Pose;

const CONTROL: &str = "chainsaw.MainCameraController";
const SHAPES: &str = "via.physics.Colliders";
/// A camada `VisualTarget`: o que só as zonas de imagem sentem (`VisualSensor`).
const SEEN: u32 = 20;
/// Nenhum objeto tem tantas formas.
const MANY: u32 = 16;

#[repr(C, align(16))]
struct Four([f32; 4]);

type GetStatic = extern "system-unwind" fn(Object) -> Object;
type Get = extern "system-unwind" fn(Object, Object) -> Object;
type With = extern "system-unwind" fn(Object, Object, Object) -> Object;
type Count = extern "system-unwind" fn(Object, Object) -> u32;
type Nth = extern "system-unwind" fn(Object, Object, u32) -> Object;
type Do = extern "system-unwind" fn(Object, Object);
type Place = extern "system-unwind" fn(Object, Object, &Four, &Four);

static STAND: Mutex<Stand> = Mutex::new(Stand::new());

pub struct Calls {
    cameras: GetStatic,
    control: Get,
    camera: Get,
    place: Place,
    free: Do,
    held: Slot,
    part: With,
    count: Count,
    shape: Nth,
    filter: Get,
    layer: Count,
    /// Desligar e ligar uma forma.
    turn: [Do; 2],
    words: Words,
}

impl Calls {
    pub fn find(types: &Db) -> Result<Self, String> {
        const ALL: &str = "chainsaw.CameraSystem";
        const SHAPE: &str = "via.physics.Collidable";
        let to = ["via.vec3", "via.Quaternion"];
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        unsafe {
            Ok(Self {
                cameras: function(types, ALL, "get_Instance", &[])?,
                control: function(types, ALL, "get_MainCameraController", &[])?,
                camera: function(types, ALL, "get_MainCamera", &[])?,
                place: function(types, CONTROL, "requestWarp", &to)?,
                free: function(types, CONTROL, "releaseWarp", &[])?,
                held: Slot::of(types, CONTROL, "_IsWarped")?,
                part: function(types, "via.GameObject", "getComponent", &["System.Type"])?,
                count: function(types, SHAPES, "get_NumColliders", &[])?,
                shape: function(types, SHAPES, "getColliders", &["System.UInt32"])?,
                filter: function(types, SHAPE, "get_FilterInfo", &[])?,
                layer: function(types, "via.physics.FilterInfo", "get_Layer", &[])?,
                turn: [
                    function(types, SHAPE, "disable", &[])?,
                    function(types, SHAPE, "enable", &[])?,
                ],
                words: Words::find(types)?,
            })
        }
    }

    /// Um quadro, antes do desenho. `view`: por onde a pessoa assiste; `None` = ela joga. Verdadeiro = a câmera do jogo está lá.
    pub fn step(&self, c: Object, view: Option<Pose>) -> bool {
        #[cfg(debug_assertions)]
        let view = view.filter(|_| !super::without("camera"));
        let all = some((self.cameras)(c));
        let Some((all, control)) = all.and_then(|all| Some((all, some((self.control)(c, all))?)))
        else {
            return false;
        };
        let held = (self.held.at(control)).and_then(|at| ProcessMemory.u8(at)) == Some(1);
        let mut stand = STAND.lock().unwrap_or_else(PoisonError::into_inner);
        let moves = stand.step(view.is_some(), held);
        if let Some(on) = moves.reach {
            self.reach(c, all, on);
            super::tell(match on {
                true => "a câmera do jogo voltou para junto de quem joga",
                false => "a câmera do jogo fica com o amigo que se assiste",
            });
        }
        if moves.free {
            (self.free)(c, control);
        }
        let Some(Pose { position, rotation }) = view.filter(|_| moves.place) else {
            return false;
        };
        let at = Four([position.x, position.y, position.z, 0.0]);
        let turn = Four([rotation.x, rotation.y, rotation.z, rotation.w]);
        (self.place)(c, control, &at, &turn);
        true
    }

    /// O que a câmera toca além das zonas de imagem: com ela longe da pessoa, nada disso pode ser acionado.
    fn reach(&self, c: Object, all: Object, on: bool) {
        let camera = some((self.camera)(c, all));
        let shapes = camera.and_then(|camera| {
            let class = self.words.class(c, SHAPES)?;
            some((self.part)(c, camera, class))
        });
        let Some(shapes) = shapes else { return };
        for n in 0..(self.count)(c, shapes).min(MANY) {
            let Some(shape) = some((self.shape)(c, shapes, n)) else {
                continue;
            };
            let filter = some((self.filter)(c, shape));
            if filter.is_none_or(|f| (self.layer)(c, f) != SEEN) {
                (self.turn[usize::from(on)])(c, shape);
            }
        }
    }
}
