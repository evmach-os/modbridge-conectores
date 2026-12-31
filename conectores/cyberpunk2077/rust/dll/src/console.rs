//! Só na compilação de desenvolvimento: executa no jogo as linhas de `chamar.txt` e escreve as respostas em
//! `respostas.txt`, na pasta do `vr.toml`. A linguagem está em `mb_cyberpunk_call::script`.

use std::fmt::Write;
use std::path::Path;
use std::sync::atomic::Ordering::SeqCst;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use mb_cyberpunk_call::{Arg, Inside, run, script, turn_on};
use mb_cyberpunk_rtti::memory::{Memory, ProcessMemory};
use mb_cyberpunk_rtti::names::cname;
use mb_cyberpunk_rtti::session::ActionSource;
use mb_loader::filelog::FileLog;
use mb_vr::math::{Quat, Vec3};

const LOOK: Duration = Duration::from_millis(200);
/// O console é olhado mais vezes: os testes esperam por ele.
const LISTEN: Duration = Duration::from_millis(50);
/// `atalho v` = apertar F8 + V, sem teclado: o jogo dos testes pode estar numa área de trabalho sem entrada.
fn shortcut(letter: &str) -> Result<String, String> {
    use mb_vr_d3d12::Command::*;
    let command = match letter {
        "t" => Screen,
        "v" => Vr,
        "d" => Stereo,
        "g" => Frames,
        "o" => Eye,
        "p" => PickEye,
        "f8" => Recenter,
        _ => return Err("atalho t, v, d, g, o, p ou f8".into()),
    };
    let vr = crate::VR.get().ok_or("o VR não começou")?;
    vr.command(command);
    Ok(format!("pedido; antes: {:?}", vr.status()))
}

/// Listar todas as funções do jogo leva alguns segundos.
const LIMIT: Duration = Duration::from_secs(20);

/// Nas sessões com o headset simulado o jogo não salva: um teste não pode deixar save na pasta do usuário. É o bloqueio que
/// o próprio jogo usa em cenas. Com o headset de verdade isto não existe.
pub fn keep_saves_safe(log: &FileLog) {
    if std::env::var_os("MODBRIDGE_SIM_DIR").is_none() {
        return;
    }
    let log = log.clone();
    std::thread::spawn(move || {
        let mut told = String::new();
        loop {
            // Cada save carregado começa sem o bloqueio: confere sempre.
            std::thread::sleep(LOOK);
            if crate::test_saves::free() {
                told.clear();
                continue;
            }
            let now = match turn_on().and_then(|()| run(LIMIT, block_saving).and_then(|r| r)) {
                Ok(true) => "teste: o jogo não vai salvar".to_string(),
                Ok(false) => continue,
                Err(e) => format!("teste: SEM o bloqueio de saves: {e}"),
            };
            if now != told {
                log.line(&now);
                told = now;
            }
        }
    });
}

/// Escreve `corpo.bin` e devolve o nome de cada osso, na ordem do arquivo.
fn recorded(inside: &Inside) -> Result<String, String> {
    let dir = std::env::var_os("MODBRIDGE_SIM_DIR").ok_or("só com o headset simulado")?;
    let (bytes, names) = mb_cyberpunk_hands::record::take().ok_or("nada gravado")?;
    let path = Path::new(&dir).join("corpo.bin");
    std::fs::write(&path, &bytes).map_err(|e| e.to_string())?;
    let mut out = format!("{} bytes", bytes.len());
    for (i, name) in names.iter().enumerate() {
        let text = inside.call_global("NameToString", &[Arg::Id(*name)]);
        let text = text.and_then(|r| r.value()).ok().and_then(|t| t.text());
        let _ = write!(out, "\nosso {i} {}", text.unwrap_or_default());
    }
    Ok(out)
}

fn lock_saves(inside: &Inside, how: &str) -> Result<(), String> {
    let systems = inside.call_static("ScriptGameInstance", "GetScriptableSystemsContainer", &[])?;
    let systems = systems.value()?.object().ok_or("sem os sistemas do jogo")?;
    let name = [Arg::Id(cname("SaveLocksManager"))];
    let locks = inside.call(systems, "Get", &name)?.value()?;
    let locks = locks.object().ok_or("sem o SaveLocksManager")?;
    inside.call(locks, how, &[Arg::Id(cname("ModBridgeTeste"))])?;
    Ok(())
}

/// `false` = ainda sem jogador.
fn block_saving(inside: &Inside) -> Result<bool, String> {
    if inside.player().is_none() {
        return Ok(false);
    }
    let blocked = || crate::save::reasons(inside).map(|r| r.iter().any(|r| r == "Script"));
    let mut before = crate::save::reasons(inside)?;
    if before.iter().any(|r| r == "Script") {
        return Ok(true);
    }
    // Já na tela de carregamento, para não haver um instante livre quando ela sair.
    before.retain(|r| r == "LoadingScreen" || r == "MainMenu");
    match (
        lock_saves(inside, "AddSaveLock").and_then(|_| blocked()),
        before.is_empty(),
    ) {
        (Ok(true), _) => Ok(true),
        // O próprio carregamento ainda impede o save.
        (_, false) => Ok(false),
        (Ok(false), true) => Err("o jogo não aceitou".into()),
        (Err(e), true) => Err(e),
    }
}

/// `pedido {"spawn_companion":{"name":"Ana"}}` = o mesmo que um script pediria pelo bridge.
fn order(json: &str) -> Result<String, String> {
    use mb_shim::json::{from_json, to_json};
    let command: mb_shim::v1::Command = from_json(json, "Command")?;
    let source = ACTIONS.get().ok_or("as ações não começaram")?;
    let result = source.execute(&command).ok_or("isto não é uma ação")?;
    Ok(to_json(&result))
}

/// As ações da sessão, para `pedido`.
pub static ACTIONS: OnceLock<Arc<dyn ActionSource>> = OnceLock::new();

fn loose(inside: &Inside, what: &str) -> Result<String, String> {
    use mb_cyberpunk_hands::loose::Loose;
    static ALL: Mutex<Vec<Loose>> = Mutex::new(Vec::new());
    /// Os números das que já existiram, para conferir que saíram.
    static IDS: Mutex<Vec<u64>> = Mutex::new(Vec::new());
    let mut ids = IDS.lock().unwrap_or_else(PoisonError::into_inner);
    let mut all = ALL.lock().unwrap_or_else(PoisonError::into_inner);
    let me = inside.player().ok_or("sem jogador")?;
    let ask = |of: u64, name: &str| Ok::<_, String>(inside.call(of, name, &[])?.value()?.floats());
    let (at, ahead) = (ask(me, "GetWorldPosition")?, ask(me, "GetWorldForward")?);
    let spot = |i: usize| {
        // Uma em cima da outra, a 1,2 m.
        let up = 1.7 - 0.25 * i as f32;
        Vec3::new(at[0] + ahead[0] * 1.2, at[1] + ahead[1] * 1.2, at[2] + up)
    };
    // De lado para V: o cano, em +Y, aponta para a direita dela.
    let side = (-ahead[1]).atan2(-ahead[0]);
    let side = Quat::from_axis_angle(Vec3::new(0.0, 0.0, 1.0), side);
    match what {
        "soltas" => {
            for data in mb_cyberpunk_hands::game::weapons_data(inside, me)? {
                let new = Loose::ask(inside, me, &data, spot(all.len()), side)?;
                all.push(new);
            }
        }
        "soltas fora" => {
            for old in all.drain(..) {
                old.drop_it(inside)?;
            }
        }
        "soltas lugar" => {
            for (i, loose) in all.iter_mut().enumerate() {
                loose.move_to(inside, spot(i), side)?;
            }
        }
        // Só conta.
        _ => {}
    }
    for id in all.iter().filter_map(Loose::id) {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    // As contagens só conferem: a que não der certo diz "não li", e o resto segue.
    let found = |id: u64| {
        let ask = [Arg::Id(id)];
        let entity = inside.call_static("ScriptGameInstance", "FindEntityByID", &ask);
        entity.ok()?.value().ok()?.object()
    };
    let mine = ProcessMemory
        .u64(me + 0x48)
        .filter(|id| found(*id) == Some(me));
    let ours = mine.map(|_| ids.iter().filter(|id| found(**id).is_some()).count());
    // Outra thread pode mudar a lista no meio da leitura. Sem V nela, não é a lista certa.
    let alive = (0..20).find_map(|_| {
        let all = mb_cyberpunk_hands::loose::alive(inside).ok()?;
        all.contains(&mine?).then_some(all.len())
    });
    let told = |n: Option<usize>| n.map_or("não li".into(), |n| n.to_string());
    let items = inside.system("gameTransactionSystem")?;
    let carried = inside.call(items, "GetItemList", &[Arg::Object(me)])?;
    let mut out = format!(
        "{} soltas; nossas no mundo: {}; no mundo: {}; no inventário: {}; V em {at:?}",
        all.len(),
        told(ours),
        told(alive),
        carried.outs.first().map_or(0, |all| all.items().len()),
    );
    for loose in all.iter() {
        match loose.object() {
            Some(o) => {
                let class = inside.class_name(o).unwrap_or_default();
                let _ = write!(out, "; {class} em {:?}", ask(o, "GetWorldPosition")?);
            }
            None => out += "; ainda não",
        }
    }
    Ok(out)
}

/// O que está preso ao corpo, a partir dos pés de V, e se o jogo o vê como um alvo.
fn worn(inside: &Inside) -> Result<String, String> {
    let me = inside.player().ok_or("sem jogador")?;
    let place =
        |of: u64| Ok::<_, String>(inside.call(of, "GetWorldPosition", &[])?.value()?.floats());
    let feet = place(me)?;
    let looked = [Arg::Object(me), Arg::Bool(false), Arg::Bool(false)];
    let targeting = inside.system("gametargetingTargetingSystem")?;
    let looked = inside.call(targeting, "GetLookAtObject", &looked);
    let looked = looked.and_then(|o| o.value()).ok().and_then(|o| o.object());
    let items = inside.system("gameTransactionSystem")?;
    let carried = inside.call(items, "GetItemList", &[Arg::Object(me)])?;
    let ids = mb_cyberpunk_hands::stowed::ids();
    let (mut here, mut out) = (0, String::new());
    for id in &ids {
        let found = inside.call_static("ScriptGameInstance", "FindEntityByID", &[Arg::Id(*id)])?;
        let Some(object) = found.value()?.object() else {
            continue;
        };
        here += 1;
        let at = place(object)?;
        let by: Vec<_> = (0..3).map(|i| format!("{:.2}", at[i] - feet[i])).collect();
        let class = inside.class_name(object).unwrap_or_default();
        let target = if looked == Some(object) { " ALVO" } else { "" };
        let _ = write!(out, "; {class} em {}{target}", by.join(" "));
    }
    Ok(format!(
        "{here} no mundo de {} já criadas; no inventário: {}; V em {feet:?}{out}; {}; {}",
        ids.len(),
        carried.outs.first().map_or(0, |all| all.items().len()),
        mb_cyberpunk_hands::game::summary(),
        mb_cyberpunk_call::summary()
    ))
}

/// Quem está em volta: registro, aparência, distância e atitude.
fn people(inside: &Inside) -> Result<String, String> {
    let me = inside.player().ok_or("sem jogador")?;
    let at = inside.call(me, "GetWorldPosition", &[])?.value()?.floats();
    let at = [at[0], at[1], at[2]].map(f64::from);
    inside.game().scan();
    let mut out = String::new();
    for e in inside.game().npcs(at, 0, 60.0, 64) {
        let found = inside.call_static("ScriptGameInstance", "FindEntityByID", &[Arg::Id(e.id)])?;
        let held = found.value()?;
        let Some(body) = held.object() else { continue };
        let ask = |name: &str| inside.call(body, name, &[]).and_then(|r| r.value());
        let look = ask("GetCurrentAppearanceName").and_then(|n| {
            let text = inside.call_global("NameToString", &[Arg::Id(n.id())])?;
            Ok(text.value()?.text().unwrap_or_default())
        });
        let yes = |name: &str| ask(name).is_ok_and(|v| v.is_true());
        let _ = writeln!(
            out,
            "{:#018x} registro={:#x} {:.0} m aparencia={} hostil={} estado={}",
            e.id,
            e.record,
            mb_cyberpunk_rtti::space::distance(at, e.position),
            look.unwrap_or_default(),
            yes("IsHostile"),
            ask("GetHighLevelStateFromBlackboard").map_or(-1, |v| v.int()),
        );
    }
    Ok(out)
}

/// Olha o arquivo até o jogo fechar. O gancho só entra na primeira vez que ele aparece.
pub fn start(log: &FileLog, dir: &Path) {
    let (log, dir) = (log.clone(), dir.to_path_buf());
    std::thread::spawn(move || {
        let ask = dir.join("chamar.txt");
        loop {
            std::thread::sleep(LISTEN);
            let Ok(text) = std::fs::read_to_string(&ask) else {
                continue;
            };
            // Antes de executar: uma linha que derrube o jogo não pode rodar de novo na próxima vez.
            if std::fs::remove_file(&ask).is_err() {
                continue;
            }
            let mut answers = String::new();
            // Vale até no menu, antes de o jogo aceitar o resto.
            if let Some(letter) = text.trim().strip_prefix("atalho ") {
                let answer = shortcut(letter).unwrap_or_else(|e| format!("ERRO {e}"));
                log.line(format!("console: {}: {answer}", text.trim()));
                let _ = std::fs::write(dir.join("respostas.txt"), answer + "\n");
                continue;
            }
            if text.trim_start().starts_with("pedido ") {
                let asked = text
                    .lines()
                    .filter_map(|l| l.trim().strip_prefix("pedido "));
                let answers: Vec<_> = asked
                    .map(|a| order(a).unwrap_or_else(|e| format!("ERRO {e}")))
                    .collect();
                log.line(format!(
                    "console: {} -> {}",
                    text.trim(),
                    answers.join(" | ")
                ));
                let _ = std::fs::write(dir.join("respostas.txt"), answers.join("\n") + "\n");
                continue;
            }
            if let Some(rest) = text.trim().strip_prefix("vr9 ") {
                let answer = crate::eye_history::console(rest, &log);
                log.line(format!("console: {}: {answer}", text.trim()));
                let _ = std::fs::write(dir.join("respostas.txt"), answer + "\n");
                continue;
            }
            // Mãos e arma na câmera e na lista do mundo ou no plano do jogo, para comparar. Fora da thread do jogo: troca código.
            if let Some(which @ ("junta" | "separada" | "lente" | "lista" | "fundo")) =
                text.trim().strip_prefix("camada ")
            {
                let both = which == "junta";
                mb_cyberpunk_stereo::layer::list_to_background(which == "fundo");
                mb_cyberpunk_stereo::layer::join(
                    both || which == "lente",
                    both || matches!(which, "lista" | "fundo"),
                );
                let answer = mb_cyberpunk_stereo::layer::summary();
                log.line(format!("console: {}: {answer}", text.trim()));
                let _ = std::fs::write(dir.join("respostas.txt"), answer + "\n");
                continue;
            }
            if let Err(e) = turn_on() {
                log.line(format!("console: {e}"));
                let _ = writeln!(answers, "ERRO {e}");
            }
            for line in text.lines().filter(|l| !l.trim().is_empty()) {
                log.line(format!("console: {line}"));
                let owned = line.to_string();
                if answers.contains("não respondeu") {
                    break;
                }
                let answer = run(LIMIT, move |inside| match owned.trim() {
                    // O último save do usuário, sem passar pelo menu; e em que ponto o jogo está.
                    "entrar" => crate::enter::load(inside),
                    "sair" => crate::enter::leave(inside),
                    "estado" => Ok(crate::enter::state(inside)),
                    // Gravar na cópia dos saves, ou voltar a não gravar.
                    "saves livres" => {
                        crate::test_saves::set_free(true)?;
                        lock_saves(inside, "RemoveSaveLock")?;
                        Ok(format!("{:?}", crate::save::reasons(inside)?))
                    }
                    "saves presos" => {
                        crate::test_saves::set_free(false)?;
                        Ok(format!("{:?}", block_saving(inside)))
                    }
                    // Onde a mão pega cada coisa à vista, na ordem dos lugares do corpo.
                    "lugares" => Ok(mb_cyberpunk_hands::act::seen()
                        .map(|p| {
                            p.map_or("-".into(), |p| format!("{:.3} {:.3} {:.3}", p.x, p.y, p.z))
                        })
                        .join(";")),
                    // As armas equipadas flutuando à frente de V, sem item no inventário.
                    "soltas" | "soltas lugar" | "soltas onde" | "soltas fora" => {
                        loose(inside, owned.trim())
                    }
                    // As armas guardadas à vista, ou não.
                    "corpo armado" | "corpo vazio" => {
                        mb_cyberpunk_hands::stowed::set_on(owned.ends_with("armado"));
                        Ok(mb_cyberpunk_hands::game::summary())
                    }
                    "corpo onde" => worn(inside),
                    // As telas em volta e onde os dedos estão nelas.
                    "telas" => Ok(mb_cyberpunk_touch::world::describe(inside)),
                    // O que as mãos poderiam pegar.
                    "gente" => people(inside),
                    "maos" => mb_cyberpunk_reach::world::describe(inside),
                    // O pulso pedido pelo controle, o desenhado e a ponta do indicador.
                    "braços" => Ok(format!("{:?}", mb_cyberpunk_hands::reaches())),
                    // A pose de V quadro a quadro: começa, e depois escreve ao lado das saídas do simulador.
                    "gravar" | "gravar 4" => {
                        let every = if owned.ends_with('4') { 4 } else { 1 };
                        mb_cyberpunk_hands::record::start(2000, every);
                        Ok(format!("gravando 2000 quadros, um a cada {every}"))
                    }
                    "gravado" => recorded(inside),
                    // O tronco recuado e virado com a pessoa, ou o da animação do jogo.
                    "tronco nosso" | "tronco do jogo" => {
                        let ours = owned.ends_with("nosso");
                        mb_cyberpunk_hands::arm_hook::TORSO.store(ours, SeqCst);
                        Ok(format!("tronco nosso: {ours}"))
                    }
                    // Com arma, a postura de mãos vazias ou a da animação do jogo.
                    "postura nossa" | "postura do jogo" => {
                        let ours = owned.ends_with("nossa");
                        mb_cyberpunk_hands::arm_hook::STANCE.store(ours, SeqCst);
                        Ok(format!("postura nossa: {ours}"))
                    }
                    // Os pés fincados no chão e o quadril embaixo da cabeça, ou as pernas da animação do jogo.
                    "pernas nossas" | "pernas do jogo" => {
                        let ours = owned.ends_with("nossas");
                        mb_cyberpunk_hands::arm_hook::GAIT.store(ours, SeqCst);
                        Ok(format!("pernas nossas: {ours}"))
                    }
                    line => match (line.strip_prefix("aparelhos"), line.strip_prefix("luneta")) {
                        (Some(part), _) => mb_cyberpunk_touch::world::devices(inside, part.trim()),
                        // Onde a arma está para o headset, e um vidro de teste.
                        (_, Some(numbers)) => crate::scope::console(inside, numbers),
                        _ => script::line(inside, line),
                    },
                });
                let answer = answer
                    .and_then(|a| a)
                    .unwrap_or_else(|e| format!("ERRO {e}"));
                let _ = writeln!(answers, "> {line}\n{answer}");
            }
            let _ = std::fs::write(dir.join("respostas.txt"), answers);
        }
    });
}
