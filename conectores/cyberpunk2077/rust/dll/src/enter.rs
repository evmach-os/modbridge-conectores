//! Só na compilação de desenvolvimento, com o headset simulado: abre o último save sem passar pelo menu e diz em que
//! ponto o jogo está. Nada aqui salva, apaga, importa ou começa um jogo.

use std::cell::RefCell;
use std::fmt::Write;
use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

use mb_cyberpunk_call::Inside;

use mb_vr_d3d12::begin::No;

use crate::save::{self, Check, reasons};

/// O save foi pedido e o mundo de antes ainda está de pé.
static ASKED: AtomicBool = AtomicBool::new(false);

#[derive(Default)]
struct Saves {
    check: Check,
    /// O save conferido no menu. Dentro da partida o jogo não conta qual é, e nenhum novo aparece com o bloqueio.
    checked: String,
}

thread_local! {
    /// Nunca é solto, como as variáveis do console: a thread do jogo só termina quando ele fecha.
    static SAVES: RefCell<ManuallyDrop<Saves>> = RefCell::default();
}

/// Abre o save do CONTINUAR, no menu principal ou por cima da partida. Só se for mesmo o mais novo da pasta.
/// Quem chama repete enquanto a resposta começar por "ainda".
pub fn load(inside: &Inside) -> Result<String, String> {
    SAVES.with_borrow_mut(|saves| load_with(inside, saves))
}

fn load_with(inside: &Inside, saves: &mut Saves) -> Result<String, String> {
    if std::env::var_os("MODBRIDGE_SIM_DIR").is_none() {
        return Err("só com o headset simulado".into());
    }
    let menu = save::at_main_menu(inside)?;
    let save = if menu {
        saves.check.step(inside).map_err(|e| match e {
            No::Yet(why) => format!("ainda {why}"),
            No::Never(why) => why,
        })?
    } else {
        if !reasons(inside)?.iter().any(|r| r == "Script") {
            return Err("a partida está sem o bloqueio de saves".into());
        }
        let save = save::newest()?;
        // Aberto sozinho pelo começo do VR, que já o conferiu.
        if !saves.checked.is_empty() && saves.checked != save.name {
            return Err(format!(
                "o save desta sessão era {:?}, e o mais novo da pasta é {}",
                saves.checked, save.name
            ));
        }
        save
    };
    saves.checked.clone_from(&save.name);
    ASKED.store(true, SeqCst);
    save::open_last(inside)?;
    let place = ["X", "Y", "Z"].map(|f| save.number(f).unwrap_or_default());
    Ok(format!(
        "carregando {} de {}; lugar {:.2} {:.2} {:.2}",
        save.name,
        if menu { "o menu" } else { "a partida" },
        place[0],
        place[1],
        place[2]
    ))
}

/// Fecha o jogo pela função do botão "Sair do jogo".
pub fn leave(inside: &Inside) -> Result<String, String> {
    if std::env::var_os("MODBRIDGE_SIM_DIR").is_none() {
        return Err("só com o headset simulado".into());
    }
    if !reasons(inside)?.iter().any(|r| r == "Script") {
        return Err("a partida está sem o bloqueio de saves".into());
    }
    let menus = save::menus(inside)?;
    let to = menus.object().ok_or("sem quem fecha o jogo")?;
    inside.call(to, "ExitGame", &[])?;
    Ok("saindo".into())
}

/// Uma linha: `menu`, `pedido`, `carregando`, `tela` (a de carregamento, com o jogador já no lugar) ou `mundo`; depois o
/// lugar do jogador, o que impede o save e o VR.
pub fn state(inside: &Inside) -> String {
    // Entre um mundo e outro não há partida, e as funções do jogo não respondem.
    let menu = save::at_main_menu(inside).unwrap_or(false);
    let locks = reasons(inside).unwrap_or_default();
    let loading = locks.iter().any(|l| l == "LoadingScreen");
    let place = inside.player().and_then(|p| {
        let at = inside.call(p, "GetWorldPosition", &[]).ok()?.value().ok()?;
        let of = |f| inside.field(&at, f).ok().map(|v| v.float());
        Some([of("X")?, of("Y")?, of("Z")?])
    });
    if place.is_none() || (loading && !menu) {
        ASKED.store(false, SeqCst);
    }
    let mut out = String::from(match (place, loading) {
        _ if ASKED.load(SeqCst) => "pedido",
        (None, _) => "carregando",
        _ if menu => "menu",
        (_, true) => "tela",
        (_, false) => "mundo",
    });
    if let Some([x, y, z]) = place {
        let _ = write!(out, " em {x:.2} {y:.2} {z:.2}");
    }
    let vr = crate::VR.get().map(|v| v.status());
    let _ = write!(out, " travas={} vr={vr:?}", locks.join(","));
    out
}
