//! O que o jogo mostra por cima do mundo: menus e pausa. Com um deles aberto, a imagem vai para a tela grande.

use mb_re_types::db::Db;
use mb_re_types::engine::Object;

type GetStatic = extern "system-unwind" fn(Object) -> Object;
type Is = extern "system-unwind" fn(Object, Object) -> bool;
type IsBy = extern "system-unwind" fn(Object, Object, u32) -> bool;
type IsAny = extern "system-unwind" fn(Object, Object, i32, i32) -> bool;

/// `chainsaw.RenderOutputType.Player_01`, e nenhum botão em especial.
const PLAYER: i32 = 0;
const ANY_BUTTON: i32 = 0;
/// `chainsaw.PauseManagerCustom.CustomPause.EventPause`: a pessoa parou a cena.
const SCENE_PAUSE: u32 = 5;

pub struct Menus {
    screens: GetStatic,
    /// Alguma tela que ouve os botões está aberta?
    listening: IsAny,
    pause: GetStatic,
    paused: Is,
    /// O mesmo, para uma pausa em especial.
    paused_by: IsBy,
}

impl Menus {
    pub fn find(types: &Db) -> Result<Self, String> {
        const SCREENS: &str = "chainsaw.GuiManager";
        const PAUSE: &str = "share.PauseManager";
        let at = |of, name, params: &[&str]| types.address(of, name, params).map(|a| a as usize);
        let screens = at(SCREENS, "get_Instance", &[])?;
        let listening = at(
            SCREENS,
            "isOpenAnyInputableGui",
            &["chainsaw.RenderOutputType", "via.hid.GamePadButton"],
        )?;
        let pause = at(PAUSE, "get_Instance", &[])?;
        // Há duas; esta é a que não pede o motivo da pausa.
        let paused = types
            .find(PAUSE)
            .map(|t| types.methods(t))
            .into_iter()
            .flatten()
            .find(|m| m.name == "isPaused" && m.params.is_empty())
            .and_then(|m| m.address)
            .ok_or("não achei share.PauseManager.isPaused")? as usize;
        let paused_by = at(PAUSE, "isPauseCustom", &["System.UInt32"])?;
        // SAFETY: o banco diz que ali estão estas funções; as assinaturas são as do motor para elas.
        unsafe {
            Ok(Self {
                screens: std::mem::transmute::<usize, GetStatic>(screens),
                listening: std::mem::transmute::<usize, IsAny>(listening),
                pause: std::mem::transmute::<usize, GetStatic>(pause),
                paused: std::mem::transmute::<usize, Is>(paused),
                paused_by: std::mem::transmute::<usize, IsBy>(paused_by),
            })
        }
    }

    /// O jogo está parado? Só dentro de uma etapa do motor, com o ambiente da thread.
    pub fn paused(&self, context: Object) -> bool {
        let pause = (self.pause)(context);
        !pause.is_null() && (self.paused)(context, pause)
    }

    /// A cena está parada? Durante uma cena, o resto do jogo já está. O mesmo cuidado de [`Self::paused`].
    pub fn scene_paused(&self, context: Object) -> bool {
        let pause = (self.pause)(context);
        !pause.is_null() && (self.paused_by)(context, pause, SCENE_PAUSE)
    }

    /// Uma tela ouve os botões? O mesmo cuidado de [`Self::paused`].
    pub fn listening(&self, context: Object) -> bool {
        let screens = (self.screens)(context);
        !screens.is_null() && (self.listening)(context, screens, PLAYER, ANY_BUTTON)
    }
}
