//! Só nas provas: quanto a imagem custa, como é feito um quadro, fotos e o salto para outra área.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};

use mb_d3d9::{device, send};
use mb_loader::filelog::FileLog;
use mb_loader::memory::{Memory, ProcessMemory, module_base};
use windows::Win32::Graphics::Direct3D9::IDirect3DDevice9;

use crate::places;

pub fn frame(device: &IDirect3DDevice9, log: &FileLog) {
    tell_cost(log);
    trace(device, log);
    jump(log);
    who(log);
    rifle(log);
    arms(log);
    icons(log);
    theirs(log);
}

/// Quanto a entrega da imagem segura o jogo, a cada dez segundos.
fn tell_cost(log: &FileLog) {
    static FRAMES: AtomicU32 = AtomicU32::new(0);
    static LAST: Mutex<Option<(Instant, Duration)>> = Mutex::new(None);
    if FRAMES.fetch_add(1, Relaxed) % 300 == 299 {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        let now = (Instant::now(), device::held());
        let (since, before) = last.replace(now).unwrap_or((now.0, now.1));
        let each = since.elapsed().as_secs_f32() / 300.0;
        let (n, [scene, copy, wait], worst) = send::cost();
        let held = (now.1 - before).as_secs_f32() * 1000.0 / 300.0;
        log.line(format!(
            "entrega: {n} quadros, cena {scene:.3} ms, cópia {copy:.3} ms, espera {wait:.3} ms, pior {worst:.3} ms; mostrar segura {held:.2} ms; {:.1} quadros por segundo",
            1.0 / each.max(1e-6)
        ));
    }
}

/// Com `MODBRIDGE_PASSOS` (segundos da partida aberta, separados por `;`), como é feito um quadro em cada um destes instantes.
fn trace(device: &IDirect3DDevice9, log: &FileLog) {
    static AT: Mutex<Option<(bool, Vec<f32>)>> = Mutex::new(None);
    let Ok(text) = std::env::var("MODBRIDGE_PASSOS") else {
        return;
    };
    let mut at = AT.lock().unwrap_or_else(|e| e.into_inner());
    let (open, at) = at.get_or_insert_with(|| {
        (
            false,
            text.split(';').filter_map(|v| v.parse().ok()).collect(),
        )
    });
    if std::mem::take(open) {
        log.line(format!(
            "passos do quadro, jogo em {:X}:\n{}",
            module_base(),
            mb_d3d9::trace::end()
        ));
    }
    let now = playing().unwrap_or(-1.0);
    if at.first().is_some_and(|t| *t <= now) {
        at.remove(0);
        mb_d3d9::trace::begin(device);
        *open = true;
    }
}

/// Desde quando a partida está aberta.
fn playing() -> Option<f32> {
    static SINCE: Mutex<Option<Instant>> = Mutex::new(None);
    let mut since = SINCE.lock().unwrap_or_else(|e| e.into_inner());
    if since.is_none() {
        let plays = crate::game::body().is_some_and(|b| b.free() && b.position != [0.0; 3]);
        *since = plays.then(Instant::now);
    }
    since.map(|s| s.elapsed().as_secs_f32())
}

/// Com `MODBRIDGE_FOTOS`, uma imagem do jogo a cada 0,7 segundo, nessa pasta. Com `MODBRIDGE_FOTOS_DE` (`de:até`, em segundos da partida
/// aberta, separados por `;`), todas as desses trechos, e só elas.
pub fn photo(device: &IDirect3DDevice9) {
    static LAST: Mutex<Option<(Instant, u32)>> = Mutex::new(None);
    let Some(dir) = std::env::var_os("MODBRIDGE_FOTOS") else {
        return;
    };
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Ok(parts) = std::env::var("MODBRIDGE_FOTOS_DE") {
        let now = playing().unwrap_or(-1.0);
        let inside = parts.split(';').any(|p| {
            let mut ends = p.split(':').filter_map(|v| v.parse::<f32>().ok());
            ends.next().is_some_and(|a| a <= now) && ends.next().is_some_and(|b| now < b)
        });
        if !inside {
            return;
        }
    } else if last.is_some_and(|(at, _)| at.elapsed() < Duration::from_millis(700)) {
        return;
    }
    let next = last.map_or(0, |(_, n)| n + 1);
    *last = Some((Instant::now(), next));
    if let Ok(picture) = mb_d3d9::picture::take(device) {
        let _ = picture.save(&std::path::Path::new(&dir).join(format!("{next:03}.bmp")));
    }
}

/// Com `MODBRIDGE_SO_IMAGEM`, tantos segundos depois da partida aberta a câmera e os botões voltam a ser os do jogo.
fn theirs(log: &FileLog) {
    static DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let after = std::env::var("MODBRIDGE_SO_IMAGEM").ok();
    let Some(after) = after.and_then(|s| s.parse::<f32>().ok()) else {
        return;
    };
    if playing().is_none_or(|t| t < after) || DONE.swap(true, Relaxed) {
        return;
    }
    // O começo de cada função, como era antes dos desvios.
    let back = [places::function::CAMERA, places::function::KEYS]
        .map(|(at, code)| ProcessMemory.write(module_base() + at, code));
    log.line(format!("câmera e botões do jogo: {back:?}"));
}

/// Com `MODBRIDGE_RIFLE`, tantos segundos depois da partida aberta há um rifle com luneta na maleta, e ele vai para a mão.
fn rifle(log: &FileLog) {
    static DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let after = std::env::var("MODBRIDGE_RIFLE").ok();
    let Some(after) = after.and_then(|s| s.parse::<f32>().ok()) else {
        return;
    };
    if DONE.load(Relaxed) || playing().is_none_or(|t| t < after) {
        return;
    }
    DONE.store(true, Relaxed);
    let bag = module_base() + places::items::BAG;
    let word = |at| ProcessMemory.u32(bag + at).unwrap_or_default();
    let who = ProcessMemory
        .u8(bag + places::items::WHO)
        .unwrap_or_default();
    let free = (0..word(places::items::COUNT).min(1024))
        .map(|i| u64::from(word(places::items::FIRST) + i * places::items::SIZE))
        .find(|at| ProcessMemory.u8(at + 4).is_some_and(|f| f & 1 == 0));
    if let Some(at) = free {
        // O número dele, um, em uso, de quem é, sem melhorias, dez balas, o lugar na maleta e dentro dela.
        let item = [46, 0, 1, 0, 1, who, 0, 0, 80, 0, 0, 0, 0, 1];
        let put = ProcessMemory.write(at, &item);
        crate::weapons::ask(crate::weapons::Pick::Slot(2));
        log.line(format!("rifle na maleta: {put}"));
    }
}

/// Com `MODBRIDGE_ICONES`, de que peças é feito o aviso da tela, a cada mudança dele.
fn icons(log: &FileLog) {
    static LAST: AtomicU32 = AtomicU32::new(0);
    static FRAMES: AtomicU32 = AtomicU32::new(0);
    if std::env::var_os("MODBRIDGE_ICONES").is_none() {
        return;
    }
    let base = module_base();
    let icon = u32::from(
        ProcessMemory
            .u8(base + places::prompt::ICON_OF_USE)
            .unwrap_or_default(),
    );
    if LAST.swap(icon, Relaxed) != icon {
        FRAMES.store(0, Relaxed);
    }
    if FRAMES.fetch_add(1, Relaxed) != 40 {
        return;
    }
    let system = base + places::prompt::DRAWINGS;
    let (Some(count), Some(first)) = (
        ProcessMemory.u32(system),
        ProcessMemory.u32(system + places::prompt::PIECES),
    ) else {
        return;
    };
    let mut out = String::new();
    for i in 0..count.min(2048) {
        let at = u64::from(first + i * places::prompt::PIECE);
        let Some(b) = ProcessMemory.array::<0x144>(at) else {
            continue;
        };
        if b[2] != 0x20 || b[0] & 1 == 0 {
            continue;
        }
        let f = |o: usize| f32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
        out += &format!(
            "\n  {:02x?} tex {:02x?} pos {:.0},{:.0} tam {:.0}x{:.0} uv {:.2},{:.2},{:.2},{:.2}",
            &b[..8],
            &b[0x78..0x7E],
            f(0x94),
            f(0x98),
            f(0xDC),
            f(0xE0),
            f(0x11C),
            f(0x120),
            f(0x124),
            f(0x128)
        );
    }
    log.line(format!("aviso {icon:02x}:{out}"));
}

/// Com `MODBRIDGE_ARMAS` (`segundos:item,item…`), tantos segundos depois da partida aberta esses itens estão na maleta, carregados.
fn arms(log: &FileLog) {
    static DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let Ok(text) = std::env::var("MODBRIDGE_ARMAS") else {
        return;
    };
    let Some((after, ids)) = text.split_once(':') else {
        return;
    };
    let after = after.parse::<f32>().unwrap_or_default();
    if DONE.load(Relaxed) || playing().is_none_or(|t| t < after) {
        return;
    }
    DONE.store(true, Relaxed);
    let bag = module_base() + places::items::BAG;
    let word = |at| ProcessMemory.u32(bag + at).unwrap_or_default();
    let who = ProcessMemory
        .u8(bag + places::items::WHO)
        .unwrap_or_default();
    let mut free = (0..word(places::items::COUNT).min(1024))
        .map(|i| u64::from(word(places::items::FIRST) + i * places::items::SIZE))
        .filter(|at| ProcessMemory.u8(at + 4).is_some_and(|f| f & 1 == 0));
    for id in ids.split(',').filter_map(|v| v.parse::<u8>().ok()) {
        let Some(at) = free.next() else { break };
        // As granadas contam pela quantidade; as outras, pelas balas dentro.
        let many = if matches!(id, 1 | 2 | 14) { 5 } else { 1 };
        let item = [id, 0, many, 0, 1, who, 0, 0, 80, 0, 0, 0, 0, 1];
        log.line(format!("item {id}: {}", ProcessMemory.write(at, &item)));
    }
}

/// Com `MODBRIDGE_AREAS`, a área e quem está perto, a cada quatro segundos.
fn who(log: &FileLog) {
    static FRAMES: AtomicU32 = AtomicU32::new(0);
    if !FRAMES.fetch_add(1, Relaxed).is_multiple_of(240)
        || std::env::var_os("MODBRIDGE_AREAS").is_none()
    {
        return;
    }
    let Some(me) = crate::game::body() else {
        return;
    };
    let game = ProcessMemory.u32(module_base() + places::GAME);
    let room = game.and_then(|g| ProcessMemory.u32(u64::from(g) + 0x4FAC));
    let (count, near) = super::crowd::told(me.position);
    let room = room.unwrap_or_default() & 0xFFFF;
    log.line(format!(
        "área {room:03x}, eu em {:.0?}: {count} ossos; tela {}, estado {:08x?}; {near}",
        me.position,
        ProcessMemory
            .u32(module_base() + places::SCREEN)
            .unwrap_or_default(),
        [0u64, 4, 8, 12].map(|i| game
            .and_then(|g| ProcessMemory.u32(u64::from(g) + 0x501C + i))
            .unwrap_or_default()),
    ));
}

/// Com `MODBRIDGE_AREAS`, vai para outra área: `segundos:área:x:y:z:giro`, separadas por `;`. A área é em hexadecimal, e os segundos contam
/// da partida aberta.
fn jump(log: &FileLog) {
    struct Trip {
        at: f32,
        room: u16,
        to: [f32; 4],
        /// Quem vai: `a`, com Ashley junto; `j`, só ela.
        with: String,
    }
    static TRIPS: Mutex<Option<Vec<Trip>>> = Mutex::new(None);
    if std::env::var_os("MODBRIDGE_AREAS").is_none() {
        return;
    }
    let mut all = TRIPS.lock().unwrap_or_else(|e| e.into_inner());
    let trips = all.get_or_insert_with(|| {
        let text = std::env::var("MODBRIDGE_AREAS").unwrap_or_default();
        let trip = |t: &str| {
            let w: Vec<_> = t.split(':').collect();
            let n = |i: usize| w.get(i)?.parse::<f32>().ok();
            Some(Trip {
                at: n(0)?,
                room: u16::from_str_radix(w.get(1)?, 16).ok()?,
                to: [n(2)?, n(3)?, n(4)?, n(5)?],
                with: w.get(6).unwrap_or(&"").to_string(),
            })
        };
        text.split(';').filter_map(trip).collect()
    });
    let Some(since) = playing() else {
        return;
    };
    // Quem se controla muda só com a área antiga já fora da memória.
    static ALONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if let Some(game) = ProcessMemory.u32(module_base() + places::GAME)
        && matches!(ProcessMemory.u8(u64::from(game) + 0x20), Some(1 | 2))
        && ALONE.load(Relaxed)
    {
        ProcessMemory.write(u64::from(game) + 0x4FC8, &[1]);
    }
    // Quem anda no meio dos inimigos para ver a imagem não pode morrer.
    let game = ProcessMemory
        .u32(module_base() + places::GAME)
        .map(u64::from);
    if let Some(game) = game.filter(|_| !trips.is_empty() || since > 3.0) {
        let life = ProcessMemory.u32(game + 0x4FB4).unwrap_or_default() >> 16;
        let now = ProcessMemory.u32(game + 0x4FB4).unwrap_or_default() & 0xFFFF;
        static BEFORE: AtomicU32 = AtomicU32::new(0);
        crate::foes::LOST.fetch_add(BEFORE.swap(life, Relaxed).saturating_sub(now), Relaxed);
        if life != 0 {
            ProcessMemory.write(game + 0x4FB4, &(life as u16).to_le_bytes());
        }
    }
    if trips.first().is_none_or(|t| t.at > since) {
        return;
    }
    let t = trips.remove(0);
    let base = module_base();
    let Some(game) = ProcessMemory.u32(base + places::GAME).map(u64::from) else {
        return;
    };
    let get = |at: u64| ProcessMemory.u32(game + at).unwrap_or_default();
    let put = |at: u64, v: u32| ProcessMemory.write(game + at, &v.to_le_bytes());
    // O mesmo que o salto de área das ferramentas do próprio jogo: destino, de onde vem e o passo que troca de área.
    put(0x68, get(0x68) | 0x8000_0000);
    for (i, v) in t.to.iter().enumerate() {
        put(0x2C + 4 * i as u64, v.to_bits());
    }
    ProcessMemory.write(game + 0x4FB0, &(get(0x4FAC) as u16).to_le_bytes());
    ProcessMemory.write(game + 0x28, &t.room.to_le_bytes());
    ProcessMemory.write(game + 0x2A, &[0]);
    ProcessMemory.write(game + 0x4FB4, &((get(0x4FB4) >> 16) as u16).to_le_bytes());
    let ashley = get(0x5028) & !0x400_0000;
    put(0x5028, ashley | if t.with == "a" { 0x400_0000 } else { 0 });
    ALONE.store(t.with == "j", Relaxed);
    put(0x20, 4);
    put(0x54, get(0x54) & 0x40);
    put(0x60, get(0x60) & 0x7FFF_FFFF);
    log.line(format!("salto para a área {:03x}", t.room));
}
