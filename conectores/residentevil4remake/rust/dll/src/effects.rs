//! O que o jogo faz com a imagem e que não serve a dois olhos: o borrão de movimento, o foco, e a suavização que mistura a imagem
//! com a anterior, que aqui é a do outro olho. Desligado só em VR; na saída, tudo volta a ser como a pessoa escolheu.

use mb_re_types::db::Db;
use mb_re_types::engine::Object;

type GetStatic = extern "system-unwind" fn(Object) -> Object;
type Read = extern "system-unwind" fn(Object, Object) -> i32;
type Write = extern "system-unwind" fn(Object, Object, i32);

/// `via.render.RenderConfig.AntiAliasingType`: só na própria imagem.
const SMAA: i32 = 3;

/// `via.render.RenderConfig`: o ajuste, o valor em VR, e se é de sim ou não.
const WANTED: [(&str, &str, i32, bool); 6] = [
    ("get_AntiAliasing", "set_AntiAliasing", SMAA, false),
    ("get_MotionBlurEnable", "set_MotionBlurEnable", 0, true),
    ("get_DepthOfFiledEnable", "set_DepthOfFiledEnable", 0, true),
    ("get_LensFlareEnable", "set_LensFlareEnable", 0, true),
    ("get_FilmGrainEnable", "set_FilmGrainEnable", 0, true),
    ("get_UpscaleType", "set_UpscaleType", 0, false),
];

pub struct Effects {
    config: GetStatic,
    all: Vec<(Read, Write, i32, bool)>,
}

/// Como a pessoa tinha deixado.
pub type Before = [i32; WANTED.len()];

impl Effects {
    pub fn find(types: &Db) -> Result<Self, String> {
        const CONFIG: &str = "via.render.RenderConfig";
        let config = types.address("via.render.Renderer", "get_RenderConfig", &[])? as usize;
        let mut all = Vec::new();
        for (get, set, value, yes_no) in WANTED {
            let get = types.address(CONFIG, get, &[])? as usize;
            let set = types.address(CONFIG, set, &[])? as usize;
            // SAFETY: o banco diz que ali estão estas funções. Um sim ou não e uma escolha passam pelo mesmo registrador.
            let pair = unsafe {
                (
                    std::mem::transmute::<usize, Read>(get),
                    std::mem::transmute::<usize, Write>(set),
                )
            };
            all.push((pair.0, pair.1, value, yes_no));
        }
        Ok(Self {
            // SAFETY: idem.
            config: unsafe { std::mem::transmute::<usize, GetStatic>(config) },
            all,
        })
    }

    /// Só dentro de uma etapa do motor, com o ambiente da thread.
    pub fn read(&self, context: Object) -> Option<Before> {
        let config = (self.config)(context);
        (!config.is_null()).then(|| {
            std::array::from_fn(|i| {
                let (read, _, _, yes_no) = self.all[i];
                let value = read(context, config);
                if yes_no { value & 0xFF } else { value }
            })
        })
    }

    fn write(&self, context: Object, values: &Before) {
        let config = (self.config)(context);
        if config.is_null() {
            return;
        }
        // Só o que mudou: alguns ajustes refazem as texturas do jogo.
        let now = self.read(context);
        for (i, (_, write, ..)) in self.all.iter().enumerate() {
            if now.is_none_or(|now| now[i] != values[i]) {
                write(context, config, values[i]);
            }
        }
    }

    pub fn turn_off(&self, context: Object) -> Option<Before> {
        let before = self.read(context)?;
        self.write(context, &std::array::from_fn(|i| self.all[i].2));
        Some(before)
    }

    pub fn give_back(&self, context: Object, before: &Before) {
        self.write(context, before);
    }
}
