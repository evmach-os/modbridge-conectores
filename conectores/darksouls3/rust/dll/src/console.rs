//! Só para testes: um controle simulado, a foto da tela e a leitura de objetos, pedidos por arquivo. O jogo roda numa área de trabalho
//! isolada, sem teclado, mouse nem foco.

use std::fmt::Write as _;
use std::path::Path;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use mb_loader::cost;
use mb_loader::filelog::FileLog;
use mb_loader::hooks::InlineHook;
use mb_loader::memory::{Memory, ProcessMemory, module_base};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CHAR, WM_KEYDOWN, WM_KEYUP};

use crate::flags::{self, Flags};
use crate::orders::Orders;
use crate::{objects, pad, session, spent, world};

static ORDERS: Mutex<Option<Orders>> = Mutex::new(None);

static WINDOW: AtomicUsize = AtomicUsize::new(0);
static SHOT: Mutex<Option<String>> = Mutex::new(None);
static SHOTS: AtomicU64 = AtomicU64::new(0);

/// Uma gravação curta: uma foto a cada tantos quadros.
struct Reel {
    path: String,
    left: u32,
    every: u32,
    frame: u32,
}

static REEL: Mutex<Option<Reel>> = Mutex::new(None);

/// O amigo de mentira: um corpo de verdade no mundo, sem sala nenhuma.
static FRIEND: Mutex<Option<(crate::friends::Friends, u32)>> = Mutex::new(None);

/// `amigo nasce X Y Z`, `amigo em X Y Z`, `amigo visto METROS`: ele nasce, muda de lugar, ou os inimigos em volta passam a vê-lo.
/// O corpo que o amigo de prova tem agora.
static WORN: Mutex<String> = Mutex::new(String::new());

fn friend(words: &[&str]) -> String {
    use mb_darksouls3_coop::{Engine, Make, Way};
    let mut worn = WORN.lock().unwrap_or_else(PoisonError::into_inner);
    let n: Vec<f32> = words[1..].iter().filter_map(|w| w.parse().ok()).collect();
    let all = session::beings();
    let mut slot = FRIEND.lock().unwrap_or_else(PoisonError::into_inner);
    let (friends, id) = slot.get_or_insert_with(Default::default);
    friends.see(&all);
    match (words[0], n.as_slice()) {
        ("nasce", &[x, y, z]) => {
            let make = Make {
                body: friends.body().unwrap_or_default(),
                at: [x, y, z],
                name: "Amigo".into(),
                peer: 2,
                record: String::new(),
                look: String::new(),
                yaw: 0.0,
            };
            if let Err(e) = friends.make(&make) {
                return e;
            }
            for _ in 0..100 {
                std::thread::sleep(Duration::from_millis(100));
                if let Some(new) = friends.made() {
                    *id = new;
                    friends.befriend(new);
                    *worn = make.body;
                    return format!("{new:x}");
                }
            }
            "não nasceu".into()
        }
        ("some", &[]) => {
            friends.remove(*id);
            "ok".into()
        }
        ("em", &[x, y, z]) => {
            friends.place(*id, [x, y, z], 0.0);
            "ok".into()
        }
        ("visto", &[far]) => {
            let Some(at) = all.iter().find(|b| b.handle == *id).map(|b| b.position) else {
                return "sem amigo".into();
            };
            let near = all.iter().filter(|b| b.hostile() && b.health[0] > 0);
            let near = near.filter(|b| world::distance(b.position, at) <= far);
            near.map(|b| {
                friends.provoke(b.handle, *id);
                format!("{:x} ", b.handle)
            })
            .collect()
        }
        // O corpo dele passa a ter o que a pessoa tem agora, como quando um amigo troca de arma.
        ("veste", &[]) => {
            let body = friends.body().unwrap_or_default();
            format!("{}", friends.dress(*id, &body))
        }
        // A pessoa aperta estes botões por um tempo, e ele recebe o que a sala mandaria: a roupa, a arma e os pedidos. O que os dois fizeram.
        ("espelha", &[_, ms, ..]) => {
            if let Some(Err(e)) = objects::mover().map(crate::walk::start) {
                return e;
            }
            let time = Duration::from_millis(ms as u64);
            pad::press(hex(words[1]).unwrap_or(0) as u16, None, time);
            let (began, mut told, mut last) = (std::time::Instant::now(), String::new(), None);
            let mut asked = String::new();
            let mut photo = words.get(3);
            while began.elapsed() < Duration::from_millis(1_900) {
                let t = began.elapsed().as_millis();
                if t > 450
                    && let Some(path) = photo.take()
                {
                    *SHOT.lock().unwrap_or_else(PoisonError::into_inner) = Some((*path).into());
                }
                let all = session::beings();
                friends.see(&all);
                if let Some(body) = friends.body()
                    && *worn != body
                    && friends.dress(*id, &body)
                {
                    *worn = body;
                    let _ = write!(told, "{t}:roupa ");
                }
                let Some(me) = all.first().filter(|b| b.player) else {
                    return "sem pessoa".into();
                };
                let yaw = world::turned(me.yaw.to_degrees());
                let way = Way {
                    ahead: [0.0; 2],
                    yaw,
                    sprint: false,
                };
                friends.steer(*id, way);
                let what = crate::friends::someone(me).asks;
                if what != asked {
                    friends.ask(*id, &what);
                    let _ = write!(told, "{t}:pede[{what}] ");
                    asked = what;
                }
                let his = all.iter().find(|b| b.handle == *id).map(|b| b.doing);
                let now = Some((me.doing, his));
                if last != now {
                    last = now;
                    let _ = write!(told, "{t}:{}/{} ", me.doing, his.unwrap_or(-1));
                }
                std::thread::sleep(Duration::from_millis(30));
            }
            friends.ask(*id, "");
            let held = |who: u32| {
                let b = all.iter().find(|b| b.handle == who)?;
                crate::person::held(b.chr).map(|h| (h.grasp, h.hands))
            };
            let me = all.first().map_or(0, |b| b.handle);
            format!("{told}{:?}/{:?}", held(me), held(*id))
        }
        // Só ele muda de arma: o código, e como a segura (1 = uma mão, 3 = as duas).
        #[cfg(debug_assertions)]
        ("arma", &[_, grasp]) => {
            let code = words[1].parse().unwrap_or(0);
            let body = friends.body().unwrap_or_default();
            let new = crate::person::armed(&body, code, grasp as u32);
            format!("{:?}", new.map(|b| friends.dress(*id, &b)))
        }
        // Um pedido, em hexadecimal, por um tempo; tudo o que o corpo dele fez desde então; e, com um arquivo no fim, a foto no meio do golpe.
        ("pede", &[_, ms]) => {
            let who = |all: &[world::Being]| {
                let b = all.iter().find(|b| b.handle == *id)?;
                Some((b.chr, b.doing, b.shown))
            };
            let Some((chr, ..)) = who(&all) else {
                return "sem amigo".into();
            };
            // Numa partida, é o rumo do amigo que liga a leitura dos pedidos dele.
            if let Some(Err(e)) = objects::mover().map(crate::walk::start) {
                return e;
            }
            friends.ask(*id, words[1]);
            let (began, mut told, mut last) = (std::time::Instant::now(), String::new(), None);
            let mut asks = true;
            let mut photo = words.get(3);
            while began.elapsed() < Duration::from_millis(1_800) {
                let t = began.elapsed().as_millis();
                if asks && t as f32 > ms {
                    friends.ask(*id, "");
                    asks = false;
                }
                if t > 450
                    && let Some(path) = photo.take()
                {
                    *SHOT.lock().unwrap_or_else(PoisonError::into_inner) = Some((*path).into());
                }
                let now = who(&session::beings());
                if last != now {
                    last = now;
                    let _ = write!(told, "{t}:{now:?} ");
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            format!("{told}{:?}", crate::person::held(chr))
        }
        _ => "amigo nasce|some|em|visto|veste|arma|pede|espelha".into(),
    }
}

/// O que cada inimigo a até 25 m do amigo (ou da pessoa) faz durante este tempo, e os projéteis que nascem.
fn lookout(seconds: f32) -> String {
    let began = std::time::Instant::now();
    let mut last = std::collections::HashMap::new();
    let mut text = String::new();
    crate::shots::BORN
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clear();
    while began.elapsed().as_secs_f32() < seconds {
        let all = session::beings();
        let t = began.elapsed().as_secs_f32();
        let me = all.first().map(|b| b.position);
        let friend = all
            .iter()
            .find(|b| b.made && !b.hostile())
            .map(|b| b.position);
        let Some(center) = friend.or(me) else {
            continue;
        };
        for b in all.iter().filter(|b| b.hostile() && b.health[0] > 0) {
            let far = world::distance(b.position, center);
            if far < 25.0 && last.insert(b.handle, (b.doing, b.alert)) != Some((b.doing, b.alert)) {
                let _ = writeln!(
                    text,
                    "{t:.2} {:x} {}:{} faz {} ve {:?} a {far:.1}",
                    b.handle, b.model, b.kind, b.doing, b.alert
                );
            }
        }
        let born = std::mem::take(
            &mut *crate::shots::BORN
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        );
        for (owner, kind, point) in born {
            let _ = writeln!(text, "{t:.2} {owner:x} PROJETIL {kind} ponto {point}");
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    text
}

/// A próxima foto da gravação, se for a vez dela.
fn next_of(reel: &mut Option<Reel>) -> Option<String> {
    let r = reel.as_mut().filter(|r| r.left > 0)?;
    r.frame += 1;
    if !r.frame.is_multiple_of(r.every) {
        return None;
    }
    r.left -= 1;
    Some(format!("{}{:03}.bin", r.path, r.frame / r.every))
}

unsafe extern "system" fn foreground() -> usize {
    WINDOW.load(Acquire)
}

/// Mudar a resolução do monitor atingiria quem usa o computador.
unsafe extern "system" fn change_display(
    _: *const u16,
    _: *const u8,
    _: usize,
    _: u32,
    _: usize,
) -> i32 {
    0
}

fn replace(library: &str, function: *const u8, detour: usize) -> Result<(), String> {
    let name: Vec<u16> = library.encode_utf16().chain([0]).collect();
    // SAFETY: nomes válidos; a função é do sistema e o desvio tem a assinatura dela.
    unsafe {
        let module = LoadLibraryW(name.as_ptr());
        let at = GetProcAddress(module, function).ok_or("função não achada")?;
        let mut hook = InlineHook::new(at as usize, detour).map_err(|e| e.to_string())?;
        hook.install().map_err(|e| e.to_string())?;
        std::mem::forget(hook);
    }
    Ok(())
}

pub fn start(log: &FileLog, dir: &Path) {
    let all = [
        (
            "user32.dll",
            c"GetForegroundWindow".as_ptr().cast(),
            foreground as *const () as usize,
        ),
        (
            "user32.dll",
            c"ChangeDisplaySettingsExW".as_ptr().cast(),
            change_display as *const () as usize,
        ),
    ];
    for (library, function, detour) in all {
        if let Err(e) = replace(library, function, detour) {
            log.line(format!("teste: {library}: {e}"));
        }
    }
    if let Err(e) = mb_d3d11::present::watch(Box::new(on_present)) {
        log.line(format!("teste: {e}"));
    }
    let (log, dir) = (log.clone(), dir.to_path_buf());
    std::thread::spawn(move || {
        let (ask, answer) = (dir.join("chamar.txt"), dir.join("respostas.txt"));
        log.line("teste: esperando pedidos");
        loop {
            std::thread::sleep(Duration::from_millis(30));
            let Ok(text) = std::fs::read_to_string(&ask) else {
                continue;
            };
            let _ = std::fs::remove_file(&ask);
            let said = text.lines().map(run).collect::<Vec<_>>().join("\n");
            let _ = std::fs::write(&answer, said);
        }
    });
}

/// 0 = nada, 1 = pôr os ganchos e guardar o próximo quadro, 2 = guardando, 3 = pronto.
static TRACE: AtomicUsize = AtomicUsize::new(0);
static PASSES: Mutex<Vec<mb_d3d11::trace::Pass>> = Mutex::new(Vec::new());
static HOOKED: std::sync::Once = std::sync::Once::new();
/// Texturas a copiar no fim do quadro, e onde gravar.
static RAWS: Mutex<Vec<(usize, String)>> = Mutex::new(Vec::new());

fn follow_trace() {
    use mb_d3d11::trace;
    match TRACE.load(Acquire) {
        1 => {
            HOOKED.call_once(|| {
                if let Err(e) = trace::install() {
                    tracing::error!("rastreio: {e}");
                }
            });
            trace::start();
            TRACE.store(2, Release);
        }
        2 => {
            *PASSES.lock().unwrap_or_else(PoisonError::into_inner) = trace::stop();
            TRACE.store(3, Release);
        }
        _ => {}
    }
    for (texture, path) in RAWS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .drain(..)
    {
        // SAFETY: só imagens do quadro guardado, que o jogo mantém enquanto não muda de resolução.
        if let Some(Ok(r)) = unsafe { mb_d3d11::picture::raw_of(texture) } {
            let head = [r.width, r.height, r.format as u32, r.pitch].map(u32::to_le_bytes);
            let _ = std::fs::write(path, [head.concat(), r.bytes].concat());
        }
    }
}

fn trace_report() -> String {
    TRACE.store(1, Release);
    for _ in 0..100 {
        std::thread::sleep(Duration::from_millis(20));
        if TRACE.load(Acquire) == 3 {
            break;
        }
    }
    let show =
        |i: &mb_d3d11::trace::Image| format!("{:x}:{}x{}f{}", i.id, i.width, i.height, i.format);
    let all = PASSES.lock().unwrap_or_else(PoisonError::into_inner);
    let lines = all.iter().map(|p| {
        let targets: Vec<_> = p.targets.iter().map(show).collect();
        let depth = p.depth.as_ref().map(show).unwrap_or_default();
        format!(
            "{:x} [{}] z={depth} {}",
            p.context,
            targets.join(" "),
            p.draws
        )
    });
    let text = lines.collect::<Vec<_>>().join("\n");
    tracing::info!("teste: quadro:\n{text}");
    text
}

fn wrote(by: &str) {
    tracing::info!("teste: gravou: {by}");
}

/// A pessoa vai de ponto em ponto pelo controle, como quem joga: `X Z anda|corre|dispara|rola` por linha, ou `para SEGUNDOS`.
fn route(text: &str) -> String {
    let mut said = String::new();
    for line in text.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        let number = |i: usize| words.get(i).and_then(|w| w.parse::<f32>().ok());
        if words.first() == Some(&"para") {
            pad::press(0, Some([0.0; 4]), Duration::from_millis(50));
            std::thread::sleep(Duration::from_secs_f32(number(1).unwrap_or(1.0)));
            continue;
        }
        let Some(to) = number(0).zip(number(1)) else {
            continue;
        };
        let how = words.get(2).copied().unwrap_or("corre");
        let (from, mut rolled) = (std::time::Instant::now(), None::<std::time::Instant>);
        let mut left = f32::NAN;
        while from.elapsed() < Duration::from_secs(12) {
            let m = &ProcessMemory;
            let me = objects::get(objects::WORLD).and_then(|w| m.ptr(w + world::WORLD_PLAYER));
            let at = me.and_then(|me| world::where_is(m, me));
            let Some((at, (look, _))) = at.zip(crate::camera::now()) else {
                break;
            };
            let goal = [to.0, at[1], to.1];
            left = world::distance(at, goal);
            if left < 1.2 {
                break;
            }
            let turn = crate::camera::toward(at, goal)[0] - look[0];
            let push = if how == "anda" { 0.5 } else { 1.0 };
            let mut buttons = 0;
            if how == "dispara" {
                buttons = pad::RUN;
            }
            if how == "rola" {
                let since = rolled.get_or_insert_with(std::time::Instant::now).elapsed();
                if since < Duration::from_millis(80) {
                    buttons = pad::RUN;
                } else if since > Duration::from_millis(900) {
                    rolled = None;
                }
            }
            let sticks = [turn.sin() * push, turn.cos() * push, 0.0, 0.0];
            pad::press(buttons, Some(sticks), Duration::from_millis(60));
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = write!(
            said,
            "{line}: {:.1} s, faltou {left:.1}; ",
            from.elapsed().as_secs_f32()
        );
    }
    said
}

fn on_present(swapchain: &mb_d3d11::present::IDXGISwapChain) {
    cost::beat(&spent::ALL);
    follow_trace();
    if WINDOW.load(Relaxed) == 0 {
        // SAFETY: objeto do jogo, vivo durante a chamada.
        if let Ok(desc) = unsafe { swapchain.GetDesc() } {
            WINDOW.store(desc.OutputWindow.0 as usize, Release);
        }
    }
    let reel = next_of(&mut REEL.lock().unwrap_or_else(PoisonError::into_inner));
    if let Some((path, p)) =
        reel.and_then(|to| Some((to, mb_d3d11::picture::take(swapchain).ok()?)))
    {
        // Gravar no disco atrasaria o quadro.
        std::thread::spawn(move || {
            let head = [p.width.to_le_bytes(), p.height.to_le_bytes()].concat();
            std::fs::write(path, [head, p.rgba].concat())
        });
    }
    let Some(path) = SHOT.lock().unwrap_or_else(PoisonError::into_inner).take() else {
        return;
    };
    if let Ok(p) = mb_d3d11::picture::take(swapchain) {
        let head = [p.width.to_le_bytes(), p.height.to_le_bytes()].concat();
        let _ = std::fs::write(path, [head, p.rgba].concat());
        SHOTS.fetch_add(1, Release);
    }
}

/// Uma mensagem só para a janela do jogo: nada passa pelo teclado de verdade.
fn post(message: u32, value: usize) {
    let window = WINDOW.load(Acquire);
    if window != 0 {
        // SAFETY: a janela é do próprio jogo; se já fechou, o Windows só recusa.
        unsafe {
            PostMessageW(
                std::ptr::with_exposed_provenance_mut(window),
                message,
                value,
                0,
            )
        };
    }
}

fn hex(text: &str) -> Option<u64> {
    u64::from_str_radix(text.trim_start_matches("0x"), 16).ok()
}

/// A classe do objeto em `at`, se for um objeto de C++ do jogo.
fn class_of(at: u64) -> Option<String> {
    let (m, base) = (ProcessMemory, module_base());
    let table = m.ptr(at)?;
    let inside = |p: u64| (base..base + 0x1000_0000).contains(&p);
    let locator = m.ptr(inside(table).then_some(table)? - 8)?;
    let described = m.u32(inside(locator).then_some(locator)? + 12)?;
    let name = m.block(base + u64::from(described) + 16, 80)?;
    let name = name.split(|b| *b == 0).next()?;
    let name = std::str::from_utf8(name).ok()?.strip_prefix(".?AV")?;
    Some(name.replace("@NS_SPRJ@@", ""))
}

/// Anda pelos ponteiros a partir de `from` até achar quem aponta para `wanted`: um endereço, ou um texto. Devolve o caminho.
fn reach(from: u64, wanted: &str, depth: usize) -> String {
    const SIZE: usize = 0x800;
    let m = &ProcessMemory;
    let address = hex(wanted).filter(|_| wanted.starts_with("0x"));
    let mut text = wanted.as_bytes().to_vec();
    text.push(0);
    let mut seen = std::collections::HashSet::from([from]);
    let mut line = vec![(from, format!("{from:x}"))];
    let mut found = Vec::new();
    for _ in 0..depth {
        for (at, path) in std::mem::take(&mut line) {
            // Um objeto perto do fim de uma página só se lê em parte.
            let Some(all) = [SIZE, 0x200, 0x80].iter().find_map(|n| m.block(at, *n)) else {
                continue;
            };
            for (i, v) in all.as_chunks::<8>().0.iter().enumerate() {
                let raw = u64::from_le_bytes(*v);
                // O Havok marca o último bit dos textos que são dele.
                let to = raw & !1;
                if !(0x1_0000..0x7FFF_FFFF_FFFF).contains(&to) {
                    continue;
                }
                let way = || format!("{path} +{:x}", i * 8);
                let hit = match address {
                    Some(a) => a == to,
                    None => m.block(to, text.len()).is_some_and(|b| b == text),
                };
                if hit {
                    found.push(format!("{} = {to:x}", way()));
                    if found.len() >= 40 {
                        return found.join("\n");
                    }
                } else if raw % 8 == 0 && seen.len() < 300_000 && seen.insert(to) {
                    line.push((to, way()));
                }
            }
        }
    }
    found.push(format!("{} objetos vistos", seen.len()));
    found.join("\n")
}

fn in_game(work: impl FnOnce() -> String + Send + 'static) -> String {
    let done = objects::creator().map(|table| crate::frame::run(table, work));
    done.map_or_else(
        || "sem partida".into(),
        |d| d.unwrap_or_else(|e| e.to_string()),
    )
}

fn run(line: &str) -> String {
    // Um comando do protocolo, como o bridge manda.
    if let Some(command) = line.strip_prefix("pede ") {
        let command = match mb_shim::json::from_json(command, "comando") {
            Ok(c) => c,
            Err(e) => return e,
        };
        let beings = session::beings();
        let now: Vec<_> = beings.iter().map(world::state).collect();
        let mut orders = ORDERS.lock().unwrap_or_else(PoisonError::into_inner);
        let orders = orders.get_or_insert_with(|| {
            // As ordens daqui também precisam de quem as continue.
            std::thread::spawn(|| {
                loop {
                    std::thread::sleep(Duration::from_millis(50));
                    let mut orders = ORDERS.lock().unwrap_or_else(PoisonError::into_inner);
                    if let Some(orders) = orders.as_mut() {
                        for said in orders.tick(&session::beings()) {
                            tracing::info!("teste: {}", mb_shim::json::to_json(&said));
                        }
                    }
                }
            });
            Orders::default()
        });
        let said = orders.answer(&command, &beings, &now);
        return said.map_or_else(|| "em andamento".into(), |s| mb_shim::json::to_json(&s));
    }
    let words: Vec<&str> = line.split_whitespace().collect();
    match words[..] {
        // Botões em hexadecimal, analógicos de -1 a 1, e por quanto tempo.
        ["pad", buttons, a, b, c, d, ms] => {
            let sticks = [a, b, c, d].map(|s| s.parse::<f32>().unwrap_or(0.0));
            let time = Duration::from_millis(ms.parse().unwrap_or(100));
            pad::press(hex(buttons).unwrap_or(0) as u16, Some(sticks), time);
            "apertado".into()
        }
        // Um invasor: vem (1) ou vai embora (0), como no jogo de um amigo; sem nada, como está cada um por perto.
        ["lados"] => {
            use crate::{flags::Flags, objects};
            let open = objects::get(objects::FLAGS).zip(objects::get(objects::FIELD));
            let flags = open.and_then(|(man, field)| Flags::open(&ProcessMemory, man, field));
            let sides = flags.map(|f| crate::levers::sides(|id| f.get(id)));
            format!("passo {} {sides:?}", crate::levers::step())
        }
        ["partes", "liga"] => {
            crate::parts::start();
            crate::draws::start();
            crate::draws::share(true);
            "ligadas".into()
        }
        ["partes"] => {
            let m = &ProcessMemory;
            let on: Vec<u32> = (crate::parts::now().into_iter())
                .filter_map(|(id, on)| on.then_some(id))
                .collect();
            let all = session::beings();
            let mut whose = String::new();
            for b in &all {
                if let Some(e) = crate::invaders::entity_of(m, b.chr).filter(|e| e % 1000 >= 800) {
                    whose += &format!(" {e} em {:.1?} vida {:?};", b.position, b.health);
                }
            }
            format!("{}\nperdidas {on:?}\nchefes{whose}", crate::parts::listed())
        }
        // De quem, qual parte, quantos décimos a menos: o que a sala pediria.
        ["parte", owner, number, gone] => {
            let n = |t: &str| t.parse::<u32>().unwrap_or(0);
            crate::parts::told(n(owner) * 640 + n(number) * 10 + n(gone) - 1, true);
            format!("{:?}", crate::friends::in_frame(crate::parts::settle))
        }
        ["bate", owner, number, damage] => {
            let n = |t: &str| t.parse::<u32>().unwrap_or(0);
            let (owner, number) = (n(owner), n(number));
            let damage = damage.parse().unwrap_or(0.0);
            let done = crate::friends::in_frame(move || crate::parts::hit(owner, number, damage));
            format!("{done:?}")
        }
        ["sorteia", first, end] => {
            let n = |t: &str| t.parse::<u32>().unwrap_or(0);
            let (first, end) = (n(first), n(end));
            let done = crate::friends::in_frame(move || crate::draws::try_one(first, end));
            format!("{done:?}")
        }
        ["invasor", entity, on] => {
            let done = crate::friends::bring(entity.parse().unwrap_or(0), on == "1");
            format!("{done:?}")
        }
        ["invasores"] => {
            let m = &ProcessMemory;
            let all = session::beings();
            let people = all.iter().filter(|b| b.model == "c0000" && !b.player);
            let told = people.map(|b| {
                let (who, off) = (crate::invaders::entity_of(m, b.chr), world::is_off(m, b.chr));
                let (at, t) = (b.position, b.thinks);
                format!(
                    "{:x} {who:?} tipo {} time {} desligado {off:?} pensa {t} ve {:?} vida {:?} em {at:.1?} faz {} mãos {:?}",
                    b.handle, b.kind, b.team, b.alert, b.health, b.doing, crate::person::held(b.chr)
                )
            });
            told.collect::<Vec<_>>().join("\n")
        }
        // Assiste à luta de um invasor e guarda os golpes dele, com a hora de cada um.
        ["luta", id, seconds] => {
            let began = std::time::Instant::now();
            let most = seconds.parse().unwrap_or(10.0);
            let (mut told, mut last) = (String::new(), None);
            let mut ears = crate::events::Ears::default();
            while began.elapsed().as_secs_f32() < most {
                let mut all = session::beings();
                // Só os ouve com um amigo no mundo.
                ears.see(&mut all, 0);
                if let Some(b) = all.iter().find(|b| Some(b.handle.into()) == hex(id)) {
                    let now = (b.act, b.doing);
                    if last.replace(now) != Some(now) {
                        let name = b
                            .act
                            .and_then(|a| crate::events::name_of(b.chr, a & 0x1FFF));
                        let t = began.elapsed().as_millis();
                        let _ = writeln!(told, "{t} {:?} {} {name:?}", b.act, b.doing);
                    }
                }
                std::thread::sleep(Duration::from_millis(30));
            }
            told
        }
        // A cópia dele, com a inteligência contida, faz estes golpes: `HORA:NÚMERO,HORA:NÚMERO`.
        ["ensaia", id, list] => {
            let Some(table) = objects::mover() else {
                return "sem quem move".into();
            };
            let _ = crate::walk::start(table);
            let mut todo: Vec<(u64, i32)> = (list.split(',').rev())
                .filter_map(|one| one.split_once(':'))
                .filter_map(|(t, n)| Some((t.parse().ok()?, n.parse().ok()?)))
                .collect();
            let most = todo.first().map_or(0, |l| l.0) + 2_000;
            let (began, mut told, mut last) = (std::time::Instant::now(), String::new(), 0);
            while began.elapsed() < Duration::from_millis(most) {
                let all = session::beings();
                let Some(b) = all.iter().find(|b| Some(b.handle.into()) == hex(id)) else {
                    return told + "sumiu";
                };
                if let Some(mover) = b.mover {
                    let ahead = [0.0; 2];
                    let course = crate::walk::Course {
                        ahead,
                        yaw: b.yaw,
                        calm: true,
                    };
                    crate::walk::steer(mover, course);
                }
                if let Some(at) = b.asks {
                    crate::asks::hush(at);
                }
                if b.helps() {
                    crate::gentle::copy(b.chr, b.handle);
                }
                let now = began.elapsed().as_millis() as u64;
                if let Some((_, n)) = todo.pop_if(|(t, _)| *t <= now) {
                    let (chr, handle) = (b.chr, b.handle);
                    // SAFETY: um quadro do jogo, com o personagem lido agora.
                    let done = crate::friends::in_frame(move || unsafe {
                        crate::acts::repeat(chr, handle, n)
                    });
                    let _ = writeln!(told, "{now} pede {n} {done:?}");
                }
                if last != b.doing {
                    last = b.doing;
                    let _ = writeln!(told, "{now} faz {last}");
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            told
        }
        // Repete num invasor um golpe, pelo número do movimento.
        ["imita", id, which] => {
            let all = session::beings();
            let Some(b) = all.iter().find(|b| Some(b.handle.into()) == hex(id)) else {
                return "não está aqui".into();
            };
            let (chr, handle, act) = (b.chr, b.handle, which.parse().unwrap_or(-1));
            // SAFETY: um quadro do jogo, com o personagem lido agora.
            let done =
                crate::friends::in_frame(move || unsafe { crate::acts::repeat(chr, handle, act) });
            format!("{done:?}")
        }
        // Uma marca de evento: lê, liga ou desliga.
        ["marca", id, ref on @ ..] => {
            let m = &ProcessMemory;
            let [man, field] =
                [objects::FLAGS, objects::FIELD].map(|w| objects::get(w).unwrap_or(0));
            let flags = Flags::open(m, man, field);
            let Some((flags, id)) = flags.zip(id.parse().ok()) else {
                return "sem partida".into();
            };
            if let ([on], Some(spot)) = (on, flags.find(id)) {
                // SAFETY: achada agora, neste processo.
                unsafe { flags::set(spot, *on == "1") };
            }
            format!("{:?} em {:x?}", flags.get(id), flags.find(id))
        }
        // Guia um personagem por um tempo: quem, o rumo, a força dele e por quanto tempo.
        ["guia", id, x, z, ms] => {
            let number = |t: &str| t.parse::<f32>().unwrap_or(0.0);
            let (x, z) = (number(x), number(z));
            let until = std::time::Instant::now() + Duration::from_millis(number(ms) as u64);
            let Some(table) = objects::mover() else {
                return "sem quem move".into();
            };
            let _ = crate::walk::start(table);
            let mut path = String::new();
            while std::time::Instant::now() < until {
                let all = session::beings();
                let who = all.iter().find(|b| Some(b.handle.into()) == hex(id));
                let Some((b, mover)) = who.and_then(|b| Some((b, b.mover?))) else {
                    return "sumiu".into();
                };
                let yaw = (-x).atan2(-z);
                let course = crate::walk::Course {
                    ahead: [x, z],
                    yaw,
                    calm: true,
                };
                crate::walk::steer(mover, course);
                let _ = write!(path, "{:.2},{:.2} ", b.position[0], b.position[2]);
                std::thread::sleep(Duration::from_millis(100));
            }
            path
        }
        // Uma função do jogo, chamada dentro de um quadro: o lugar no executável e os argumentos.
        // O intervalo real entre os quadros de poses enviados desde a última pergunta.
        ["envios"] => {
            let all =
                std::mem::take(&mut *spent::SENT.lock().unwrap_or_else(PoisonError::into_inner));
            let mut gaps: Vec<f64> = (all.windows(2))
                .map(|w| (w[1] - w[0]).as_secs_f64() * 1e3)
                .collect();
            gaps.sort_by(f64::total_cmp);
            let at = |p: usize| gaps.get(gaps.len().saturating_sub(1) * p / 100).copied();
            let mean = gaps.iter().sum::<f64>() / gaps.len().max(1) as f64;
            format!(
                "{} quadros, média {mean:.2} ms, [5, 50, 95, 100]% {:.1?}",
                all.len(),
                [5, 50, 95, 100].map(at)
            )
        }
        // A força do rumo de quem dispara; e a de cada um agora, com o rumo que o jogo deu.
        ["disparada", power] => {
            let power: f32 = power.parse().unwrap_or(2.0);
            crate::walk::SPRINT.store(power.to_bits(), Release);
            "feito".into()
        }
        ["rumos"] => {
            let mut text = String::new();
            for b in session::beings() {
                let Some(at) = b.mover.filter(|_| b.player || b.asks.is_some()) else {
                    continue;
                };
                let vector = |to: u64| ProcessMemory.array::<16>(at + to).unwrap_or_default();
                let all = [0x10, 0x20, 0x30, 0x40, 0xA0, 0xB0].map(|to| {
                    let raw = vector(to);
                    let v = raw
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|v| f32::from_le_bytes(*v));
                    (
                        to,
                        v.map(|v| (v * 100.0).round() / 100.0).collect::<Vec<_>>(),
                    )
                });
                if b.player || text.len() < 1500 {
                    let _ = writeln!(text, "{:x} {} {all:x?}", b.handle, b.player);
                }
            }
            text
        }
        // Os eventos de um corpo, pelo endereço dele: escuta, conta o que ouviu, lista os nomes, dispara.
        ["ouve", chr] => {
            crate::events::listen(hex(chr).unwrap_or(0));
            "ouvindo".into()
        }
        ["ouviu", chr] => crate::events::heard(hex(chr).unwrap_or(0)).join(" "),
        ["nomes", chr] => crate::events::names(hex(chr).unwrap_or(0)).join("\n"),
        // Tudo o que cada tipo de criatura daqui sabe fazer, num arquivo por tipo. Devolve os que ainda não têm o deles.
        ["listas", folder] => {
            let mut lacking = Vec::new();
            for b in session::beings() {
                let model = world::state(&b).r#type;
                let path = std::path::Path::new(folder).join(format!("{model}.txt"));
                if b.player || b.made || path.exists() {
                    continue;
                }
                let names = crate::events::names(b.chr);
                if names.is_empty() {
                    lacking.push(format!("{:x}/{model}", b.handle));
                } else {
                    let _ = std::fs::write(path, names.join("\n"));
                }
            }
            lacking.join(" ")
        }
        ["evento", chr, name] => {
            let (chr, name) = (hex(chr).unwrap_or(0), name.to_string());
            // SAFETY: um quadro do jogo; só nos testes, com o personagem achado por quem pede.
            in_game(move || unsafe { crate::events::fire(chr, &name) }.to_string())
        }
        ["agarra", a, b, number] => {
            let [a, b] = [a, b].map(|t| hex(t).unwrap_or(0));
            let number = number.parse().unwrap_or(0);
            // SAFETY: como acima.
            in_game(move || unsafe { crate::grab::start(a, b, number) }.to_string())
        }
        // Zera a vida, com ou sem o aviso de que morreu preso.
        ["zera", chr, held] => {
            let (chr, held) = (hex(chr).unwrap_or(0), held == "1");
            in_game(move || {
                let life = ProcessMemory
                    .ptr(chr + 0x1F90)
                    .and_then(|m| ProcessMemory.ptr(m + 0x18));
                let done = life.map(|l| ProcessMemory.write(l + 0xD8, &0i32.to_le_bytes()));
                // SAFETY: como acima.
                format!("{done:?} {}", held && unsafe { crate::grab::dies(chr) })
            })
        }
        ["rota", path] => route(&std::fs::read_to_string(path).unwrap_or_default()),
        ["chama", at, ref with @ ..] => {
            let at = module_base() + hex(at).unwrap_or(0);
            let with: Vec<u64> = with.iter().filter_map(|w| hex(w)).collect();
            let arg = move |i: usize| with.get(i).copied().unwrap_or(0);
            let Some(table) = objects::creator() else {
                return "sem quem cria personagens".into();
            };
            let done = crate::frame::run(table, move || {
                type Any = unsafe extern "system" fn(u64, u64, u64, u64) -> u64;
                // SAFETY: só nos testes, com o endereço conferido por quem pede.
                unsafe {
                    let f = std::mem::transmute::<usize, Any>(at as usize);
                    f(arg(0), arg(1), arg(2), arg(3))
                }
            });
            format!("{done:x?}")
        }
        // Quem grava neste endereço; 0 = para.
        ["vigia", at] => format!(
            "{} linhas",
            mb_loader::who::watch(hex(at).unwrap_or(0), false, wrote)
        ),
        ["vigia", at, "le"] => format!(
            "{} linhas",
            mb_loader::who::watch(hex(at).unwrap_or(0), true, wrote)
        ),
        // Quem assiste: de onde e para onde.
        ["assiste", x, y, z, a, b, c] => {
            let n = |t: &str| t.parse::<f32>().unwrap_or(0.0);
            let (eye, look) = ([n(x), n(y), n(z)], [n(a), n(b), n(c)]);
            crate::fallen::watch(Some(mb_darksouls3_coop::View { eye, look }));
            "assistindo".into()
        }
        ["assiste"] => {
            crate::fallen::watch(None);
            "não assiste".into()
        }
        ["custo", seconds] => cost::measure(seconds.parse().unwrap_or(5), &spent::ALL),
        // Os nossos ganchos só passam adiante, para comparar.
        ["parado", on] => {
            spent::STILL.store(on == "1", Release);
            "feito".into()
        }
        // Como se um amigo tivesse derrotado este chefe agora.
        ["pedido", flag] => {
            crate::beaten::ask(flag.parse().unwrap_or(0));
            "pedido".into()
        }
        ["quadro"] => trace_report(),
        // O que chegou à tela num segundo.
        ["etapas"] => mb_d3d11::feed::look_inside(),
        // Para onde a câmera do jogo aponta, em graus; e, com 1 ou 0, se ela volta a girar sozinha em VR.
        ["giro", ref rest @ ..] => {
            if let Some(on) = rest.first() {
                crate::steady::LOOSE.store(*on == "1", Relaxed);
            }
            let now = crate::camera::now();
            format!("{:?}", now.map(|(a, _)| a.map(|v| v.to_degrees().round())))
        }
        // Armas de prova: lugar=código, e o feitiço por último.
        #[cfg(debug_assertions)]
        ["veste", ref rest @ ..] => {
            let pairs = rest.iter().filter_map(|w| w.split_once('='));
            let worn: Vec<(usize, u32)> = pairs
                .filter_map(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)))
                .collect();
            let spell = rest.iter().find_map(|w| w.parse().ok());
            crate::asks::TEST_AMMO.store(50, Release);
            in_game(move || format!("{:?}", crate::person::arm_me(&worn, spell)))
        }
        #[cfg(debug_assertions)]
        ["atributos", all] => {
            let all = all.parse().unwrap_or(10);
            in_game(move || format!("{:?}", crate::person::traits_of_me(all)))
        }
        // Um lote de itens da tabela do jogo, só para quem testa.
        #[cfg(debug_assertions)]
        ["premia", lot] => {
            let lot = lot.parse().unwrap_or(0);
            in_game(move || format!("{:?}", crate::gifts::test_award(lot)))
        }
        #[cfg(debug_assertions)]
        ["viaja", fire] => {
            let fire = fire.parse().unwrap_or(0);
            in_game(move || crate::fallen::travel(fire))
        }
        #[cfg(debug_assertions)]
        ["fogueiras"] => {
            let all = objects::get(objects::PARAMS)
                .and_then(|p| crate::params::bonfires(&ProcessMemory, p));
            let all = all.unwrap_or_default();
            let all = all.iter().map(|f| f.entity.to_string());
            all.collect::<Vec<_>>().join(" ")
        }
        #[cfg(debug_assertions)]
        ["escadas"] => {
            crate::ambush::start();
            let m = &ProcessMemory;
            let maps = objects::get(objects::MAPS).unwrap_or(0);
            let all = crate::beaten::ladders(m).into_iter();
            let all = all.map(|e| format!("{e} {:.2?}", crate::doors::place_of(m, maps, e)));
            all.collect::<Vec<_>>().join("\n")
        }
        #[cfg(debug_assertions)]
        ["objetos", far] => {
            let m = &ProcessMemory;
            let me = objects::get(objects::WORLD).and_then(|w| m.ptr(w + world::WORLD_PLAYER));
            let here = me.and_then(|me| world::where_is(m, me));
            let Some((here, maps)) = here.zip(objects::get(objects::MAPS)) else {
                return "sem partida".into();
            };
            let all = crate::doors::parts_near(m, maps, here, far.parse().unwrap_or(40.0));
            let all = format!("aqui {here:.2?}\n{}", all.join("\n"));
            tracing::info!("teste: objetos\n{all}");
            all
        }
        // Os golpes dados pelo movimento dos braços.
        ["golpes"] => crate::swings::told(),
        #[cfg(debug_assertions)]
        ["fora", far, around, tall] => {
            let all = [far, around, tall].map(|n| n.parse().unwrap_or(0.0));
            *crate::vr::OUTSIDE
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = all;
            "feito".into()
        }
        // A ficha da pessoa, e a linha de cada arma que ela leva.
        #[cfg(debug_assertions)]
        ["ficha"] => {
            let m = &ProcessMemory;
            let me = objects::get(objects::WORLD).and_then(|w| m.ptr(w + world::WORLD_PLAYER));
            let sheet = me.and_then(|me| m.ptr(me + 0x1FA0)).unwrap_or(0);
            let all = me.and_then(|me| world::hands_of(m, me));
            let table = objects::get(objects::PARAMS);
            let row = |code: u32| table.and_then(|t| crate::params::weapon(m, t, code));
            let rows = all.map(|(h, _)| h.all().map(|h| h.map(|c| (c, row(c)))));
            format!("{sheet:x} {all:?} {rows:x?}")
        }
        // As armas de uma família: código, nome e o começo da linha de cada uma.
        #[cfg(debug_assertions)]
        ["familia", wanted] => {
            let m = &ProcessMemory;
            let wanted = wanted.parse().unwrap_or(0u8);
            let (table, texts) = (objects::get(objects::PARAMS), objects::get(objects::TEXTS));
            let Some((table, texts)) = table.zip(texts) else {
                return "sem tabelas".into();
            };
            let all = crate::params::all_weapons(m, table).unwrap_or_default();
            let told = |(code, row): (u32, u64)| {
                let raw = m.block(row, 0x260)?;
                (raw.get(0xE3) == Some(&wanted)).then_some(())?;
                let name = crate::texts::find(m, texts, crate::texts::WEAPONS, code)?;
                let n = |at: usize| u16::from_le_bytes([raw[at], raw[at + 1]]);
                let all = [0, 0xE0, 0xE2, 0xE4, 0xE6, 0x100, 0x102, 0x104, 0x106].map(n);
                (code % 10_000 == 0).then(|| format!("{code} {name} {all:x?}"))
            };
            all.into_iter()
                .filter_map(told)
                .collect::<Vec<_>>()
                .join("\n")
        }
        #[cfg(debug_assertions)]
        ["arma", code] => {
            let table = objects::get(objects::PARAMS).unwrap_or(0);
            let row = crate::params::weapon(&ProcessMemory, table, code.parse().unwrap_or(0));
            format!("{:x}", row.unwrap_or(0))
        }
        #[cfg(debug_assertions)]
        ["corpo"] => crate::carry::told(),
        ["toques"] => format!("{:?}", mb_vr_d3d12::wrist::ITEMS.lock()),
        ["palma"] => mb_vr_d3d12::wrist::WHY
            .lock()
            .map(|w| w.clone())
            .unwrap_or_default(),
        ["amigo", ref rest @ ..] if !rest.is_empty() => {
            crate::shots::start();
            friend(rest)
        }
        ["olheiro", seconds] => {
            crate::shots::start();
            lookout(seconds.parse().unwrap_or(5.0))
        }
        // Como a cópia de um inimigo repete um golpe: a animação pedida, sem inteligência nenhuma por trás.
        ["golpeia", id, which] => {
            let all = session::beings();
            let who = all.iter().find(|b| Some(b.handle.into()) == hex(id));
            let ask = who.and_then(|b| Some((b.clone(), which.parse::<i32>().ok()?)));
            let Some((b, n)) = ask else {
                return "sem ele".into();
            };
            match world::enemy_move(n) {
                // SAFETY: um quadro do jogo; só nos testes, com o personagem achado agora.
                Some(name) => {
                    in_game(move || unsafe { crate::events::fire(b.chr, &name) }.to_string())
                }
                None => format!(
                    "{:?}",
                    world::animate(&b, n).map(|(at, b)| ProcessMemory.write(at, &b))
                ),
            }
        }
        ["endereco", id] => (session::beings().iter())
            .find(|b| Some(b.handle.into()) == hex(id))
            .map_or_else(String::new, |b| format!("{:x}", b.chr)),
        ["times"] => session::beings()
            .iter()
            .map(|b| {
                format!(
                    "{} {} {} {:?} {:?}",
                    b.model, b.name, b.team, b.alert, b.health
                )
            })
            .collect::<Vec<_>>()
            .join("\n"),
        ["chefe", team] => {
            crate::hud::TEAM.store(team.parse().unwrap_or(7), Relaxed);
            "ok".into()
        }
        // Os ossos do personagem neste instante.
        // As seis armas no corpo desenhado: o que foi posto, e como cada peça está presa.
        ["vestidas"] => crate::objects::get(crate::objects::WORLD)
            .and_then(|w| ProcessMemory.ptr(w + crate::world::WORLD_PLAYER))
            .and_then(|me| crate::head::drawn(&ProcessMemory, me))
            .map_or_else(|| "sem personagem".into(), crate::worn::told),
        ["ossos"] => crate::objects::get(crate::objects::WORLD)
            .and_then(|w| ProcessMemory.ptr(w + crate::world::WORLD_PLAYER))
            .and_then(|me| crate::arms::told(&ProcessMemory, me))
            .unwrap_or_else(|| "sem personagem".into()),
        // Onde o jogo guarda a junta `n`, em relação à de cima e ao corpo, e o lugar dela agora.
        ["junta", n] => crate::objects::get(crate::objects::WORLD)
            .and_then(|w| ProcessMemory.ptr(w + crate::world::WORLD_PLAYER))
            .and_then(|me| crate::arms::joint(&ProcessMemory, me, n.parse().ok()?))
            .unwrap_or_else(|| "sem personagem".into()),
        ["ritmo"] => {
            let count = || {
                let shown = mb_vr_d3d12::flat::SHOWN.each_ref().map(|n| n.load(Relaxed));
                (mb_d3d11::present::frames(), shown)
            };
            let (from, began) = (count(), std::time::Instant::now());
            let _ = mb_d3d11::feed::given();
            std::thread::sleep(Duration::from_secs(3));
            let (to, s) = (count(), began.elapsed().as_secs_f64());
            let rate = |a: f64, b: f64| (b - a) / s;
            format!(
                "jogo {:.1}/s, mostrados {:.1} reais + {:.1} gerados, [entregues, sem lugar] {:?}\n{}",
                rate(from.0 as f64, to.0 as f64),
                rate(from.1[0].into(), to.1[0].into()),
                rate(from.1[1].into(), to.1[1].into()),
                mb_d3d11::feed::given(),
                mb_latency::service::summary()
            )
        }
        // Trabalho a mais para a placa em cada quadro, para ver a fila encher.
        ["carga", copies] => {
            mb_d3d11::probe::LOAD.store(copies.parse().unwrap_or(0), Release);
            "carregada".into()
        }
        // Do comando até a imagem.
        ["atraso", times] => {
            let game = mb_d3d11::probe::Game {
                look: || {
                    let ahead = mb_vr::math::Vec3::FORWARD;
                    let v = crate::scene::look()?.camera.rotation.rotate(ahead);
                    Some([v.x, v.y, v.z])
                },
                turn: |right, time| {
                    let side = if right { 0.8 } else { -0.8 };
                    pad::press(0, Some([0.0, 0.0, side, 0.0]), time);
                },
            };
            match mb_d3d11::probe::run(game, times.parse().unwrap_or(20)) {
                Ok(text) => text,
                Err(e) => format!("ERRO {e}"),
            }
        }
        ["fita", count, path] => {
            let patience = Duration::from_secs(8);
            let count = count.parse().unwrap_or(8);
            let path = std::path::PathBuf::from(path);
            // À parte: durante a gravação ainda chegam pedidos, como o de um golpe.
            std::thread::spawn(
                move || match mb_vr_d3d12::tape::record(path, count, 1, patience) {
                    Ok(text) => tracing::info!("teste: fita gravada: {text}"),
                    Err(e) => tracing::error!("teste: fita: {e}"),
                },
            );
            "gravando".into()
        }
        ["crua", id, path] => {
            let texture = hex(id).unwrap_or(0) as usize;
            let known = PASSES.lock().unwrap_or_else(PoisonError::into_inner);
            let known = known
                .iter()
                .any(|p| p.targets.iter().chain(&p.depth).any(|i| i.id == texture));
            if !known {
                return "não está no quadro".into();
            }
            (RAWS.lock().unwrap_or_else(PoisonError::into_inner)).push((texture, path.into()));
            std::thread::sleep(Duration::from_millis(400));
            "pedida".into()
        }
        ["texto", text] => {
            for letter in text.encode_utf16() {
                post(WM_CHAR, letter.into());
                std::thread::sleep(Duration::from_millis(60));
            }
            "escrito".into()
        }
        // Código virtual da tecla, em hexadecimal.
        ["tecla", key] => {
            let key = hex(key).unwrap_or(0) as usize;
            post(WM_KEYDOWN, key);
            std::thread::sleep(Duration::from_millis(80));
            post(WM_KEYUP, key);
            "apertada".into()
        }
        ["filma", path, count, every] => {
            let number = |text: &str, most| text.parse().unwrap_or(1).clamp(1, most);
            *REEL.lock().unwrap_or_else(PoisonError::into_inner) = Some(Reel {
                path: path.into(),
                left: number(count, 300),
                every: number(every, 60),
                frame: 0,
            });
            "gravando".into()
        }
        // Quem, a partir do personagem da pessoa (ou de um endereço), aponta para um texto ou 0xENDEREÇO.
        ["acha", from, wanted, depth] => {
            let me = || session::beings().first().map(|b| b.chr);
            let Some(from) = (if from == "eu" { me() } else { hex(from) }) else {
                return "sem personagem".into();
            };
            reach(from, wanted, depth.parse().unwrap_or(4))
        }
        ["numeros", at, lines] => {
            let (at, lines) = (hex(at).unwrap_or(0), lines.parse().unwrap_or(4usize));
            let Some(all) = ProcessMemory.block(at, lines * 16) else {
                return "não deu para ler".into();
            };
            (all.as_chunks::<16>().0.iter().enumerate())
                .map(|(i, row)| {
                    let n = row
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|v| f32::from_le_bytes(*v));
                    let n: Vec<_> = n.map(|v| format!("{v:.3}")).collect();
                    format!("{:x}: {}", i * 16, n.join(" "))
                })
                .collect::<Vec<_>>()
                .join("\n")
        }
        ["foto", path] => {
            let before = SHOTS.load(Acquire);
            *SHOT.lock().unwrap_or_else(PoisonError::into_inner) = Some(path.into());
            for _ in 0..200 {
                std::thread::sleep(Duration::from_millis(10));
                if SHOTS.load(Acquire) != before {
                    return "gravada".into();
                }
            }
            "sem foto".into()
        }
        // O amigo da sala passa a ser a própria pessoa; e o que aconteceu desde a última pergunta.
        #[cfg(debug_assertions)]
        ["espelho", "liga"] => {
            crate::mirror::ON.store(true, Release);
            "ligado".into()
        }
        #[cfg(debug_assertions)]
        ["espelho"] => crate::mirror::told(),
        ["estado"] => format!(
            "{} quadros, {} conversas recusadas, começou offline: {}, objetos {:x?}",
            mb_d3d11::present::frames(),
            mb_loader::offline::refused(),
            crate::offline::done(),
            [0, 1, 2, 3, 4, 5].map(objects::get)
        ),
        ["saves"] => format!("{} caminhos trocados", mb_loader::saves::moved()),
        ["quem"] => session::beings()
            .iter()
            .map(|b| {
                let s = world::state(b);
                let at = b.position;
                format!(
                    "{:x} {} {:?} {at:.1?} {}/{} giro {:.0} faz {} mostra {}",
                    b.handle,
                    s.r#type,
                    s.name,
                    s.health,
                    s.max_health,
                    b.yaw.to_degrees(),
                    b.doing,
                    b.shown
                )
            })
            .collect::<Vec<_>>()
            .join("\n"),
        // Cada palavra de um objeto, com a classe do que ela aponta.
        ["ver", at, len] => {
            let (Some(at), Some(len)) = (hex(at), hex(len)) else {
                return "ver ENDEREÇO TAMANHO".into();
            };
            let mut text = String::new();
            for off in (0..len).step_by(8) {
                let Some(bytes) = ProcessMemory.array::<8>(at + off) else {
                    break;
                };
                let word = u64::from_le_bytes(bytes);
                if word == 0 {
                    continue;
                }
                let [a, b] = [0, 4].map(|i| {
                    let half: [u8; 4] = bytes[i..i + 4].try_into().unwrap_or_default();
                    (i32::from_le_bytes(half), f32::from_le_bytes(half))
                });
                let _ = write!(
                    text,
                    "{off:x} {word:x} {} {:.3} {} {:.3}",
                    a.0, a.1, b.0, b.1
                );
                let _ = writeln!(text, " {}", class_of(word).unwrap_or_default());
            }
            text
        }
        _ => "não conheço".into(),
    }
}
