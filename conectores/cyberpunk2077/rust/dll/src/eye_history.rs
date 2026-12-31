//! Um histórico do DLSS para cada olho no modo "full" (`mb_framegen::per_eye`). Desligado até ser pedido.

#[cfg(debug_assertions)]
use mb_cyberpunk_stereo::depth;
use mb_framegen::per_eye::{self, Lens};
#[cfg(debug_assertions)]
use std::ffi::c_void;

use mb_vr_d3d12::two_eyes::{Lenses, sides};

/// O jogo entrega a imagem sem HUD ao gerador dele: a mesma, ponto a ponto, prova qual das apresentadas é a de verdade.
///
/// # Safety
/// Argumentos do jogo para `slSetTag`.
#[cfg(debug_assertions)]
unsafe fn record_clean(
    viewport: *const c_void,
    tags: *const c_void,
    count: u32,
    commands: *mut c_void,
) {
    // SAFETY: contrato desta função.
    unsafe {
        per_eye::note_tags(viewport, tags, count, commands);
        if mb_vr_d3d12::tape::is_armed() && !commands.is_null() {
            per_eye::each_tag(tags, count, |kind, resource, state, area| {
                // 7 = a cor dos materiais, sem luz: não tem ruído.
                let what = match kind {
                    2 => "semhud",
                    7 => "material",
                    _ => return,
                };
                let text = format!("{area:?}");
                mb_vr_d3d12::tape::input(what, commands, resource, state, 0, text);
            });
        }
    }
}

/// Os olhos que o jogo desenha agora. `None` = um só.
pub fn set(eyes: Option<&Lenses>) {
    per_eye::set_eyes(eyes.map(|e| sides(e).map(|(aside, tangents)| Lens { aside, tangents })));
}

#[cfg(debug_assertions)]
pub fn turn_on(log: impl Fn(&str) + Send + 'static) -> Result<(), String> {
    per_eye::turn_on(log)?;
    depth::intercept(Some((per_eye::note_tags, per_eye::evaluate)));
    Ok(())
}

#[cfg(debug_assertions)]
pub fn turn_off() {
    per_eye::turn_off();
    depth::intercept(None);
}

/// `vr9 ...`, só para testes.
#[cfg(debug_assertions)]
pub fn console(line: &str, log: &mb_loader::filelog::FileLog) -> String {
    let words: Vec<&str> = line.split_whitespace().collect();
    let number = |i: usize| words.get(i).and_then(|w| w.parse::<f32>().ok());
    match words[..] {
        ["estado"] => {
            let watching = per_eye::observe();
            std::thread::sleep(std::time::Duration::from_millis(300));
            format!("{watching:?} {}\n{}", per_eye::summary(), per_eye::describe())
        }
        ["olhos", "sim"] => {
            let log = log.clone();
            match turn_on(move |text| log.line(text)) {
                Ok(()) => "um DLSS por olho".into(),
                Err(e) => format!("ERRO {e}"),
            }
        }
        ["olhos", "nao"] => {
            let text = per_eye::summary();
            turn_off();
            text
        }
        // O da avaliação do jogo e o da de cada olho.
        ["tremor", ..] => match (number(1), number(2)) {
            (Some(whole), Some(eye)) => {
                per_eye::set_jitter(whole, eye);
                format!("tremor horizontal x{whole}; por olho x{eye}")
            }
            _ => "ERRO vr9 tremor INTEIRA OLHO".into(),
        },
        ["quadros", which] => {
            crate::wish::force(match which {
                "sim" => Some(true),
                "nao" => Some(false),
                _ => None,
            });
            format!("quadros intermediários: {}", crate::buffers::more_frames())
        }
        // Imagens do headset desde a última pergunta.
        ["imagens"] => {
            static LAST: std::sync::Mutex<Option<(std::time::Instant, u64)>> =
                std::sync::Mutex::new(None);
            let count = mb_vr_d3d12::pace::IMAGES.load(std::sync::atomic::Ordering::Relaxed);
            let now = (std::time::Instant::now(), count);
            let old = LAST.lock().unwrap_or_else(|e| e.into_inner()).replace(now);
            old.map_or("contando".into(), |(at, n)| {
                let seconds = at.elapsed().as_secs_f64();
                format!("{:.1} imagens por segundo", (count - n) as f64 / seconds)
            })
        }
        ["ritmo"] => format!(
            "{:?}\n{:?}, {} chamadas\n{}\n{}",
            mb_vr_d3d12::pace::PACE.ratio(),
            mb_vr_d3d12::pace::PACE.take_seen(),
            mb_vr_d3d12::pace::PACE.calls(),
            mb_framegen::reflex::summary(),
            mb_latency::service::summary()
        ),
        // Sem headset: andar X Y e virar X Y, de -1 a 1.
        ["analogico", a, b, c, d] => {
            let sticks = [a, b, c, d].map(|s| s.parse().unwrap_or(0.0));
            mb_cyberpunk_hands::hook::pushed::set(sticks);
            "empurrado".into()
        }
        // Quadros por segundo no monitor desde a última pergunta: os do jogo e os gerados.
        ["monitor"] => {
            use std::sync::atomic::Ordering::Relaxed;
            static LAST: std::sync::Mutex<Option<(std::time::Instant, [u32; 2])>> =
                std::sync::Mutex::new(None);
            let shown = [0, 1].map(|i| mb_vr_d3d12::flat::SHOWN[i].load(Relaxed));
            let now = (std::time::Instant::now(), shown);
            let old = LAST.lock().unwrap_or_else(|e| e.into_inner()).replace(now);
            old.map_or("contando".into(), |(at, n)| {
                let seconds = at.elapsed().as_secs_f32();
                let [real, made] = [0, 1].map(|i| (shown[i] - n[i]) as f32 / seconds);
                format!("{real:.1} do jogo e {made:.1} gerados por segundo")
            })
        }
        // Processador, placa e resposta, por quadro.
        ["tempos"] => mb_framegen::reflex::times::ask(),
        // `vr9 fita IMAGENS TIPOS PASTA`: as próximas apresentadas, com fundo, vetores e, com a geração do jogo, a sem HUD.
        ["fita", count, kinds, ..] => {
            let dir = line.splitn(4, ' ').nth(3).unwrap_or_default();
            let (count, kinds) = (count.parse().unwrap_or(20), kinds.parse().unwrap_or(3));
            if let Err(e) = crate::buffers::listen() {
                return format!("ERRO {e}");
            }
            depth::intercept(Some((record_clean, per_eye::evaluate)));
            let _ = per_eye::observe();
            mb_vr_d3d12::tape::name_with(|| mb_framegen::presenting_frame().unwrap_or(0));
            let patience = std::time::Duration::from_secs(8);
            match mb_vr_d3d12::tape::record(dir.into(), count, kinds, patience) {
                Ok(text) => format!("gravado: {text}"),
                Err(e) => format!("ERRO {e}"),
            }
        }
        // A geração do jogo: um gerado por real, e o que ela diz de si em 1 s.
        ["dlssg", ref which @ ..] => {
            if let [one] = which {
                mb_framegen::probe::ONE.store(*one == "um", std::sync::atomic::Ordering::Release);
                std::thread::sleep(std::time::Duration::from_millis(300));
            }
            mb_framegen::probe::watch(std::time::Duration::from_secs(1))
        }
        // `vr9 travada mostrar|desenho MS DAQUI_A`: uma vez, na thread do jogo.
        ["travada", place, _, _] => {
            let [ms, wait] = [2, 3].map(|i| number(i).unwrap_or(0.0) as u64);
            let place = place.to_string();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(wait));
                crate::pairing::set_stall(&place, ms);
            });
            crate::pairing::summary()
        }
        ["nosso", which] => {
            crate::wish::own(which == "sim");
            std::thread::sleep(std::time::Duration::from_millis(1500));
            format!("{} | {}", mb_dlss::service::summary(), per_eye::summary())
        }
        // `vr9 espera propria|driver`
        ["espera", which] => {
            mb_latency::service::prefer_own(which == "propria");
            std::thread::sleep(std::time::Duration::from_millis(500));
            mb_latency::service::summary()
        }
        // `vr9 resposta on|boost|off|game`
        ["resposta", which] => {
            let all = mb_vr_d3d12::config::Latency::ALL;
            let Some(choice) = all.into_iter().find(|r| r.name() == which) else {
                return "ERRO vr9 resposta on|boost|off|game".into();
            };
            crate::own_latency::configure(choice);
            std::thread::sleep(std::time::Duration::from_millis(500));
            mb_latency::service::summary()
        }
        ["dlss", _] => {
            let mode = number(1).filter(|n| *n >= 0.0).map(|n| n as u32);
            let size = mb_framegen::scale::honor(mode.is_some());
            let asked = mb_cyberpunk_stereo::resolution::ask_dlss(mode);
            format!("{size:?} {asked:?} {}", mb_framegen::scale::changed())
        }
        ["video"] => {
            let all = mb_cyberpunk_stereo::resolution::options();
            let line = |(i, v): (usize, &u32)| format!("{:x}={v:x}", i * 4);
            all.iter().enumerate().map(line).collect::<Vec<_>>().join(" ")
        }
        ["partes"] => crate::pairing::summary(),
        // Onde tocar cada item do HUD na mão.
        // Quantas imagens do meio e do jogo o headset mostrou desde a última vez.
        ["meio"] => format!("{:?}", mb_vr_d3d12::SHOWN.each_ref().map(|n| n.swap(0, std::sync::atomic::Ordering::Relaxed))),
        ["itens"] => format!("{:?}", mb_vr_d3d12::wrist::ITEMS.lock()),
        // Uma opção interna do jogo, pelo endereço do valor: `f` = número, `b` = sim ou não.
        ["opcoes", part] => options(part),
        ["opcao", rva, kind, value] => {
            let at = u64::from_str_radix(rva, 16).map(|r| mb_cyberpunk_rtti::memory::module_base() + r);
            let (Ok(at), Ok(value)) = (at, value.parse::<f32>()) else {
                return "ERRO vr9 opcao RVA f|b VALOR".into();
            };
            let to = std::ptr::with_exposed_provenance_mut::<u8>(at as usize);
            // SAFETY: só em teste; o endereço é o de uma opção do jogo, que é memória dele e aceita escrita.
            unsafe {
                match kind {
                    "f" => to.cast::<f32>().write_volatile(value),
                    _ => to.write_volatile(u8::from(value != 0.0)),
                }
            }
            format!("{rva} = {value}")
        }
        ["alcance", _] => match number(1) {
            Some(reach) => {
                mb_vr_d3d12::pace::set_reach(reach);
                format!("movimento levado até {reach}")
            }
            None => "ERRO vr9 alcance 0..1".into(),
        },
        ["segura", which] => {
            let wait: fn() = || mb_vr_d3d12::pace::PACE.wait();
            mb_framegen::reflex::also_wait((which == "sim").then_some(wait));
            format!("espera junto do Reflex: {which}")
        }
        ["limite", _] => match number(1) {
            Some(us) => {
                mb_framegen::reflex::set_limit(us as u32);
                format!("limite do Reflex: {us} us")
            }
            None => "ERRO vr9 limite MICROSSEGUNDOS".into(),
        },
        // Sem tocar nas opções do jogo: `vr9 reflex 0|1|2|jogo`.
        ["reflex", _] => {
            let mode = number(1).map(|m| m as u32);
            mb_framegen::reflex::force_mode(mode);
            format!("Reflex: {mode:?} (vazio = o do jogo)")
        }
        _ => "ERRO vr9 ritmo | alcance N | segura sim|nao | limite US | estado | olhos sim|nao | tremor INTEIRA OLHO | quadros sim|nao|menu".into(),
    }
}

/// As opções internas do jogo com `part` no nome ou no grupo: endereço, grupo/nome e os 8 bytes do valor.
#[cfg(debug_assertions)]
fn options(part: &str) -> String {
    use mb_cyberpunk_rtti::memory::{Memory, ProcessMemory, module_base};
    let (base, m) = (module_base(), &ProcessMemory);
    let text = |at: u64| {
        let near = (base..base + 0x600_0000).contains(&at);
        let bytes = near.then(|| m.block(at, 48)).flatten()?;
        let end = bytes.iter().position(|b| *b == 0).filter(|n| *n > 1)?;
        let word = bytes[..end].iter().all(|b| b.is_ascii_graphic());
        word.then(|| String::from_utf8_lossy(&bytes[..end]).into_owned())
    };
    let part = part.to_lowercase();
    let mut out = Vec::new();
    for rva in (0x4CD_0000..0x4D1_0000u64).step_by(8) {
        let at = base + rva;
        let names = [8, 16].map(|o| m.u64(at + o).and_then(text));
        let [Some(name), Some(group)] = names else {
            continue;
        };
        let full = format!("{group}/{name}");
        if full.to_lowercase().contains(&part) {
            let value = [0x28, 0x30, 0x38].map(|o| m.u64(at + o).unwrap_or_default());
            out.push(format!("{rva:x} {full} {value:x?}"));
        }
    }
    out.join("\n")
}
