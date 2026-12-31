//! O save do CONTINUAR: qual é, e abri-lo pela função do próprio botão. Nada aqui salva, apaga, importa ou começa um jogo.

use std::path::PathBuf;

use mb_cyberpunk_call::{Arg, Held, Inside, Reply};
use mb_cyberpunk_rtti::names::cname;
use mb_vr_d3d12::begin::No;

const GAME: &str = "ScriptGameInstance";

/// O que o jogo guarda ao lado de um save.
pub struct Save {
    pub name: String,
    text: String,
}

impl Save {
    pub fn number(&self, field: &str) -> Option<f64> {
        let after = self.text.split_once(&format!("\"{field}\":"))?.1;
        let end = after.find([',', '}', '\n']).unwrap_or(after.len());
        after[..end].trim().parse().ok()
    }
}

/// O save gravado por último na pasta do usuário.
pub fn newest() -> Result<Save, String> {
    let home = std::env::var_os("USERPROFILE").ok_or("sem a pasta do usuário")?;
    let dir = PathBuf::from(home).join(r"Saved Games\CD Projekt Red\Cyberpunk 2077");
    let all = std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let last = all
        .flatten()
        .filter_map(|e| {
            let file = e.path().join("metadata.9.json");
            let when = file.metadata().ok()?.modified().ok()?;
            Some((when, e.file_name().to_string_lossy().into_owned(), file))
        })
        .max()
        .ok_or("nenhum save na pasta")?;
    let text = std::fs::read_to_string(&last.2).map_err(|e| e.to_string())?;
    Ok(Save { name: last.1, text })
}

/// O objeto dos menus que fala com o jogo.
pub fn menus(inside: &Inside) -> Result<Held, String> {
    let scenario = inside.create("inkMenuScenario")?;
    let scenario = scenario.object().ok_or("sem o menu")?;
    inside
        .call(scenario, "GetSystemRequestsHandler", &[])?
        .value()
}

pub fn yes(reply: Reply) -> Result<bool, String> {
    reply.value().map(|v| v.is_true())
}

/// O menu principal está aberto, sem nenhuma partida por trás.
pub fn at_main_menu(inside: &Inside) -> Result<bool, String> {
    let menus = menus(inside)?;
    let to = menus.object().ok_or("sem o menu")?;
    yes(inside.call(to, "IsPreGame", &[])?)
}

/// Por que o jogo não salva agora. Vazio = ele pode salvar.
pub fn reasons(inside: &Inside) -> Result<Vec<String>, String> {
    let reply = inside.call_static(GAME, "IsSavingLocked", &[])?;
    let locks = reply.outs.first().map(Held::items).unwrap_or_default();
    let name = |lock: &Held| {
        let reason = inside.field(lock, "reason").ok()?;
        inside.enum_name(&reason)
    };
    Ok(locks.iter().filter_map(name).collect())
}

/// Confere, em algumas perguntas, se o CONTINUAR abriria mesmo o save mais novo da pasta.
#[derive(Default)]
pub struct Check {
    /// Onde o jogo escreve os dados do save que ele abriria.
    info: Option<Held>,
}

impl Check {
    /// No menu principal. Chame de novo enquanto for [`No::Yet`].
    pub fn step(&mut self, inside: &Inside) -> Result<Save, No> {
        let menus = menus(inside)?;
        let to = menus.object().ok_or("sem quem carrega o save")?;
        if !yes(inside.call(to, "HasLastCheckpoint", &[])?)? {
            return Err(No::Yet("sem um save para continuar"));
        }
        let event = Arg::Id(cname("OnSaveMetadataReady"));
        let copy = Arg::Id(cname("CopySaveMetaData"));
        let Some(info) = &self.info else {
            // Sem este pedido o jogo ignora o de carregar. A resposta chega em alguns quadros.
            let info = inside.create("SaveGroupInfo")?;
            inside.call(to, "RegisterToCallback", &[event, Arg::Held(&info), copy])?;
            inside.call(to, "RequestSavesForLoad", &[])?;
            self.info = Some(info);
            return Err(No::Yet("lendo a lista de saves"));
        };
        let save = newest()?;
        let at = info.object().ok_or("os dados do save sumiram")?;
        for field in ["playTime", "playthroughTime"] {
            let game = inside.get(at, field)?.float();
            let file = save.number(field).ok_or("não entendi o save")?;
            if game == 0.0 {
                return Err(No::Yet("lendo os dados do save"));
            }
            if (game - file).abs() > 0.01 {
                return Err(No::Never(format!(
                    "CONTINUAR abriria outro save: {field} {game}, e em {} é {file}",
                    save.name
                )));
            }
        }
        inside.call(
            to,
            "UnregisterFromCallback",
            &[event, Arg::Held(info), copy],
        )?;
        self.info = None;
        Ok(save)
    }
}

/// O mesmo que apertar CONTINUAR.
pub fn open_last(inside: &Inside) -> Result<(), String> {
    let menus = menus(inside)?;
    let to = menus.object().ok_or("sem quem carrega o save")?;
    inside.call(to, "LoadLastCheckpoint", &[Arg::Bool(false)])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_os_numeros_do_save() {
        let save = Save {
            name: "QuickSave-0".into(),
            text: "{\"a\": {\"playTime\":120.5,\n\"playthroughTime\": 98.25}}".into(),
        };
        assert_eq!(save.number("playTime"), Some(120.5));
        assert_eq!(save.number("playthroughTime"), Some(98.25));
        assert_eq!(save.number("level"), None);
    }
}
