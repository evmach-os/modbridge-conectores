//! Uma frase curta na tela, pela mesma mensagem que o jogo usa para os avisos dele.

use std::time::Duration;

use mb_cyberpunk_call::{Arg, Inside, run, turn_on};
use mb_vr_d3d12::Log;

const SHOWN: f64 = 3.0;
const LIMIT: Duration = Duration::from_millis(500);

/// Volta na hora. Sem conseguir mostrar (fora de uma partida não há onde), só escreve no log.
pub fn show(text: &str, log: &Log) {
    let (text, log) = (text.to_string(), Log::clone(log));
    let work = move || {
        let shown = turn_on().and_then(|()| run(LIMIT, move |inside| write(inside, &text))?);
        if let Err(e) = shown {
            log.line(format!("sem aviso na tela: {e}"));
        }
    };
    let _ = std::thread::Builder::new()
        .name("mb-aviso".into())
        .spawn(work);
}

fn write(inside: &Inside, text: &str) -> Result<(), String> {
    const MISSING: &str = "sem os avisos do jogo";
    let boards = inside.system("gameBlackboardSystem")?;
    let all = inside.call_global("GetAllBlackboardDefs", &[])?.value()?;
    let place = inside.get(all.object().ok_or(MISSING)?, "UI_Notifications")?;
    let slot = inside.get(place.object().ok_or(MISSING)?, "OnscreenMessage")?;
    let board = inside.call(boards, "Get", &[Arg::Held(&place)])?.value()?;
    let fields = [
        ("isShown", Arg::Bool(true)),
        ("duration", Arg::Float(SHOWN)),
        ("message", Arg::Text(text)),
    ];
    let message = inside.variant(&inside.structure("SimpleScreenMessage", &fields)?)?;
    let args = [Arg::Held(&slot), Arg::Held(&message), Arg::Bool(true)];
    inside.call(board.object().ok_or(MISSING)?, "SetVariant", &args)?;
    Ok(())
}
