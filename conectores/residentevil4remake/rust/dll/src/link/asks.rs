//! Só para as provas: responde às perguntas do arquivo de `MODBRIDGE_PERGUNTA_MODS`, todas no mesmo quadro, em `resposta.txt` ao lado
//! ([`mb_re_types::ask`]). `$jogador` é quem joga e `$inimigo0`, `$inimigo1`… os que estão por perto; `$pessoa0`…
//! são os personagens das cenas, como o corpo de um amigo.

use std::collections::HashMap;
use std::path::PathBuf;

use mb_re_types::ask::Asker;
use mb_re_types::engine::{Engine, Object};

use super::{Is, Remake};

pub struct Asks {
    file: PathBuf,
    asker: Asker,
}

impl Asks {
    pub fn new(engine: &Engine) -> Option<Self> {
        let file = std::env::var_os("MODBRIDGE_PERGUNTA_MODS")?;
        Some(Self {
            file: file.into(),
            asker: Asker::new(engine.types().ok()?),
        })
    }

    pub fn answer(&self, context: Object, game: &Remake) {
        let Ok(text) = std::fs::read_to_string(&self.file) else {
            return;
        };
        _ = std::fs::remove_file(&self.file);
        let (mut known, mut foes, mut people) = (HashMap::new(), 0, 0);
        for b in game.everyone() {
            match b.is {
                Is::Player => _ = known.insert("jogador".into(), b.who),
                Is::Partner => _ = known.insert("parceiro".into(), b.who),
                Is::Foe => {
                    known.insert(format!("inimigo{foes}"), b.who);
                    foes += 1;
                }
                Is::Person => {
                    known.insert(format!("pessoa{people}"), b.who);
                    people += 1;
                }
            }
        }
        let mut said = String::new();
        for line in text.lines().filter(|l| !l.is_empty()) {
            // SAFETY: quem chama está dentro de uma etapa do motor, com o ambiente dela.
            let answer = unsafe { self.asker.ask_and_keep(context, line, &mut known) };
            let answer = answer.unwrap_or_else(|e| format!("ERRO {e}"));
            said += &format!("{line} → {answer}\n");
        }
        crate::carry::answer(self.file.with_file_name("resposta.txt"), said);
    }
}
