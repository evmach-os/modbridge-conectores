//! As trocas no jogo. Dentro dele só há contas, atômicos e uma trava curta: nenhuma alocação ou espera.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU64, Ordering::*};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use mb_cyberpunk_rtti::memory::{ProcessMemory, module_base};
use mb_loader::hooks::{HookError, InlineHook, VtableHook};
use mb_vr::body::BODY;
use mb_vr::hands::{FULL, HANDS, RUMBLE, WORLD};
use mb_vr::head::{FOLLOWING, SLOT};
use mb_vr::{Hand, InputState};
use mb_vr_hands::walk::Walk;

use crate::act;
use crate::layout::{self, Layout, RUMBLE_INDEX, WINDOW};
use crate::moves::{Around, Moves, Out};
use crate::pad::{Gamepad, KEYS, Mapper, Pulls, REQUESTS, Snap, State, button, merge};
use crate::rules::{self, Seen};

type GetState = unsafe extern "system" fn(u32, *mut State) -> u32;
type Foreground = unsafe extern "system" fn() -> usize;
type CanRumble = extern "system-unwind" fn(u32) -> bool;
type DoRumble = extern "system-unwind" fn(*const u8, f32, f32) -> u32;

/// O controle que somos: o primeiro.
const INDEX: u32 = 0;
/// `AK_Success`, do som do jogo.
const DONE: u32 = 1;
/// Uma vibração nossa.
const PULSE: Duration = Duration::from_millis(60);
/// Quanto insistir quando uma thread do jogo está bem no trecho trocado.
const RETRY: Duration = Duration::from_secs(2);

/// O jogo em que estamos e as funções originais. Nunca é liberado: uma chamada pode estar no meio.
struct Target {
    base: u64,
    layout: &'static Layout,
    get_state: GetState,
    foreground: Foreground,
    can_rumble: CanRumble,
    rumble: DoRumble,
}

static TARGET: AtomicPtr<Target> = AtomicPtr::new(std::ptr::null_mut());
/// Falso = os desvios só repassam. Vale mesmo que alguma troca não possa ser desfeita.
static ENABLED: AtomicBool = AtomicBool::new(false);
/// Desligado, mas o jogo ainda vê um controle parado.
static QUIET: AtomicBool = AtomicBool::new(false);
static MAPPER: Mutex<Pad> = Mutex::new(Pad::new());
/// Os movimentos das mãos. `None` = ainda não ligou.
static MOVES: Mutex<Option<Moves>> = Mutex::new(None);

static READS: AtomicU64 = AtomicU64::new(0);
static MOVED: AtomicU64 = AtomicU64::new(0);
static RUMBLES: AtomicU32 = AtomicU32::new(0);
/// Vezes que o som procurou um controle que vibra.
static SEARCHES: AtomicU32 = AtomicU32::new(0);
/// Golpes dados com as mãos.
static SWINGS: AtomicU32 = AtomicU32::new(0);
static PANICS: AtomicU32 = AtomicU32::new(0);

/// As últimas mudanças de botões que o jogo recebeu, só nas compilações de teste. Não aloca no quadro.
#[cfg(debug_assertions)]
mod seen {
    use super::*;

    /// Cada uma: ms, os nossos botões, os do controle real e os que outra parte pediu, 16 bits de cada.
    static LAST: [AtomicU64; 24] = [const { AtomicU64::new(0) }; 24];
    static COUNT: AtomicU32 = AtomicU32::new(0);
    static BEFORE: AtomicU64 = AtomicU64::new(0);

    pub fn note(ours: u16, real: u16, asked: u16) {
        let [a, b] = ours.to_le_bytes();
        let [c, d] = real.to_le_bytes();
        let [e, f] = asked.to_le_bytes();
        let now = u64::from_le_bytes([a, b, c, d, e, f, 0, 0]);
        if BEFORE.swap(now, Relaxed) != now {
            let at = COUNT.fetch_add(1, Relaxed) as usize % LAST.len();
            LAST[at].store(now | (act::clock() & 0xFFFF) << 48, Relaxed);
        }
    }

    pub fn summary() -> String {
        let n = COUNT.load(Relaxed) as usize;
        let lines = (n.saturating_sub(LAST.len())..n).map(|i| {
            let v = LAST[i % LAST.len()].load(Relaxed);
            let bits = |shift: u32| (v >> shift) & 0xFFFF;
            let [ms, ours, real, asked] = [48, 0, 16, 32].map(bits);
            format!(" {ms}ms {ours:04x}/{real:04x}/{asked:04x}")
        });
        format!(
            "; botões (nossos/reais/pedidos):{}",
            lines.collect::<String>()
        )
    }
}
#[cfg(not(debug_assertions))]
mod seen {
    pub fn note(_: u16, _: u16, _: u16) {}

    pub fn summary() -> &'static str {
        ""
    }
}

/// O controle montado, com a contagem de mudanças que o XInput promete.
struct Pad {
    pulls: Pulls,
    mapper: Mapper,
    snap: Snap,
    walk: Walk,
    /// Desde quando o Y está seguro.
    wheel: Option<Instant>,
    last: Gamepad,
    changes: u32,
}

impl Pad {
    const fn new() -> Self {
        Self {
            pulls: Pulls::new(),
            mapper: Mapper::new(KEYS),
            snap: Snap::new(KEYS),
            walk: Walk::new(),
            wheel: None,
            last: Gamepad {
                buttons: 0,
                left_trigger: 0,
                right_trigger: 0,
                left: [0; 2],
                right: [0; 2],
            },
            changes: 0,
        }
    }
}

struct Installed {
    pointers: [VtableHook; 2],
    code: [InlineHook; 2],
    target: &'static Target,
}

impl Installed {
    fn code_changed(&self) -> bool {
        self.code.iter().any(|h| h.is_installed())
    }

    /// # Safety
    /// O contrato de [`install`].
    unsafe fn install(&mut self) -> Result<(), HookError> {
        for h in &mut self.code {
            // SAFETY: contrato desta função.
            retry(|| unsafe { h.install() })?;
        }
        for h in &mut self.pointers {
            // SAFETY: idem.
            unsafe { h.install() }?;
        }
        Ok(())
    }

    /// Tenta desfazer tudo, mesmo que uma parte falhe. `keep_pad` deixa o controle no lugar, parado.
    ///
    /// # Safety
    /// O contrato de [`install`].
    unsafe fn uninstall(&mut self, keep_pad: bool) -> Result<(), HookError> {
        let [pad, window] = &mut self.pointers;
        let pointers = [
            // SAFETY: contrato desta função.
            if keep_pad {
                Ok(())
            } else {
                unsafe { pad.uninstall() }
            },
            // Com o controle parado no lugar, nos testes ele ainda pode ser empurrado, e a janela nunca está na frente.
            if keep_pad && cfg!(debug_assertions) {
                Ok(())
            } else {
                // SAFETY: idem.
                unsafe { window.uninstall() }
            },
        ];
        // SAFETY: idem.
        let code = self
            .code
            .each_mut()
            .map(|h| retry(|| unsafe { h.uninstall() }));
        pointers.into_iter().chain(code).collect()
    }
}

static INSTALLED: Mutex<Option<Installed>> = Mutex::new(None);

/// Os controles do headset passam a jogar. Em erro nada muda no jogo, e o texto diz o motivo. Repetir não faz mal.
///
/// Pode levar alguns segundos: não chame da thread do jogo.
pub fn turn_on() -> Result<(), String> {
    if ENABLED.load(SeqCst) {
        return Ok(());
    }
    let base = module_base();
    let layout = layout::verify(&ProcessMemory, base);
    // SAFETY: `verify` conferiu cada byte das funções no executável do processo.
    unsafe { install(base, layout) }
}

/// Desliga e devolve o jogo como estava. Mesmo com erro, os controles do headset já não valem.
///
/// Sem um controle de verdade ligado, fica no lugar dele um parado, até o jogo fechar: se ele sumisse, o jogo pausaria com
/// "Controle desconectado".
pub fn turn_off() -> Result<(), String> {
    let mut installed = INSTALLED.lock().unwrap_or_else(PoisonError::into_inner);
    ENABLED.store(false, SeqCst);
    RUMBLE.clear();
    REQUESTS.clear();
    let Some(i) = installed.as_mut() else {
        return Ok(());
    };
    let mut real = State::default();
    let installed = i.pointers[0].is_installed();
    // SAFETY: a função original do Windows, com uma estrutura nossa.
    let keep_pad = installed && unsafe { (i.target.get_state)(INDEX, &mut real) } != 0;
    QUIET.store(keep_pad, SeqCst);
    // SAFETY: o executável do jogo nunca é descarregado.
    unsafe { i.uninstall(keep_pad) }
        .map_err(|e| format!("os controles do headset pararam, mas uma troca ficou no lugar: {e}"))
}

/// Contagem desde a última vez que ligou, para o log.
pub fn summary() -> String {
    format!(
        "controles: {} leituras do jogo, {} com algo apertado, {} vibrações ({} procuras), {} golpes, {} falhas{}",
        READS.load(Relaxed),
        MOVED.load(Relaxed),
        RUMBLES.load(Relaxed),
        SEARCHES.load(Relaxed),
        SWINGS.load(Relaxed),
        PANICS.load(Relaxed),
        seen::summary()
    )
}

/// Liga com um formato já conferido. Separada de [`turn_on`] para os testes usarem um jogo falso.
///
/// # Safety
/// Se `layout` for `Ok`, as funções e os ponteiros dele existem em `base`, com as assinaturas descritas nele, até o
/// processo acabar.
#[doc(hidden)]
pub unsafe fn install(base: u64, layout: Result<&'static Layout, String>) -> Result<(), String> {
    let mut installed = INSTALLED.lock().unwrap_or_else(PoisonError::into_inner);
    if ENABLED.load(SeqCst) {
        return Ok(());
    }
    // Se da última vez algo não saiu, o código no lugar ainda é o nosso.
    let stuck = installed
        .as_ref()
        .is_some_and(|i| i.target.base == base && i.code_changed());
    if !stuck {
        let layout = layout?;
        let same = installed
            .as_ref()
            .is_some_and(|i| i.target.base == base && i.target.layout == layout);
        if !same {
            // SAFETY: contrato desta função.
            *installed = Some(unsafe { prepare(base, layout) }?);
        }
    }
    let i = installed.as_mut().expect("preparado acima");
    TARGET.store(std::ptr::from_ref(i.target).cast_mut(), SeqCst);
    *MAPPER.lock().unwrap_or_else(PoisonError::into_inner) = Pad::new();
    REQUESTS.clear();
    *MOVES.lock().unwrap_or_else(PoisonError::into_inner) = Some(Moves::new());
    for counter in [&READS, &MOVED] {
        counter.store(0, Relaxed);
    }
    for counter in [&RUMBLES, &SEARCHES, &SWINGS, &PANICS] {
        counter.store(0, Relaxed);
    }
    // SAFETY: `TARGET` já tem as funções originais, e esta biblioteca nunca é descarregada.
    if let Err(e) = unsafe { i.install() } {
        // SAFETY: idem.
        let _ = unsafe { i.uninstall(false) };
        return Err(format!("não liguei os controles do headset: {e}"));
    }
    ENABLED.store(true, SeqCst);
    Ok(())
}

/// # Safety
/// O de [`install`].
unsafe fn prepare(base: u64, layout: &'static Layout) -> Result<Installed, String> {
    let address = |rva: u32| (base + u64::from(rva)) as usize;
    let failed = |e: HookError| format!("não preparei os controles do headset: {e}");
    let pointer = |rva: u32, detour: usize| {
        let mut table = address(rva);
        // SAFETY: contrato de `install`: `table` aponta para o ponteiro de importação, como numa tabela virtual.
        unsafe { VtableHook::new((&raw mut table).cast(), 0, detour) }.map_err(failed)
    };
    // SAFETY: contrato de `install`.
    let code =
        |rva: u32, detour: usize| unsafe { InlineHook::new(address(rva), detour) }.map_err(failed);
    let pointers = [
        pointer(layout.iat_get_state, get_state as *const () as usize)?,
        pointer(layout.iat_foreground, foreground as *const () as usize)?,
    ];
    let code = [
        code(layout.can_rumble.rva, can_rumble as *const () as usize)?,
        code(layout.rumble.rva, rumble as *const () as usize)?,
    ];
    // SAFETY: as assinaturas são as do Windows e as de `Layout`.
    let target = Box::leak(Box::new(unsafe {
        Target {
            base,
            layout,
            get_state: std::mem::transmute::<usize, GetState>(pointers[0].original()),
            foreground: std::mem::transmute::<usize, Foreground>(pointers[1].original()),
            can_rumble: std::mem::transmute::<usize, CanRumble>(code[0].trampoline()),
            rumble: std::mem::transmute::<usize, DoRumble>(code[1].trampoline()),
        }
    }));
    Ok(Installed {
        pointers,
        code,
        target,
    })
}

fn retry(mut f: impl FnMut() -> Result<(), HookError>) -> Result<(), HookError> {
    let start = Instant::now();
    loop {
        match f() {
            Err(HookError::Busy(_)) if start.elapsed() < RETRY => {
                std::thread::sleep(Duration::from_millis(2));
            }
            r => return r,
        }
    }
}

fn target() -> &'static Target {
    // SAFETY: gravado antes das trocas e nunca liberado.
    unsafe { &*TARGET.load(Acquire) }
}

/// Um erro nosso não pode derrubar o jogo: desliga e segue como se não estivéssemos aqui.
fn guarded<T>(f: impl FnOnce() -> Option<T>) -> Option<T> {
    if !ENABLED.load(Acquire) {
        return None;
    }
    catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|_| {
        PANICS.fetch_add(1, Relaxed);
        ENABLED.store(false, SeqCst);
        None
    })
}

/// No lugar de `XInputGetState`.
unsafe extern "system" fn get_state(index: u32, out: *mut State) -> u32 {
    // SAFETY: os argumentos são os da chamada do jogo.
    let result = unsafe { (target().get_state)(index, out) };
    if index != INDEX || out.is_null() {
        return result;
    }
    let state = guarded(|| {
        // SAFETY: com sucesso, o Windows preencheu a estrutura.
        let real = if result == 0 {
            unsafe { *out }
        } else {
            State::default()
        };
        Some(joined(real))
    });
    let state = match state {
        Some(state) => state,
        #[cfg(debug_assertions)]
        None if pushed::any() => pushed::state(),
        None if result != 0 && QUIET.load(Acquire) => State::default(),
        None => return result,
    };
    // SAFETY: o jogo passa uma estrutura dele, viva durante a chamada.
    unsafe { *out = state };
    0
}

/// Só para testes: os analógicos empurrados sem headset.
#[cfg(debug_assertions)]
pub mod pushed {
    use super::*;

    static STICKS: [AtomicU32; 4] = [const { AtomicU32::new(0) }; 4];
    static PACKET: AtomicU32 = AtomicU32::new(0);

    /// Esquerdo e direito, `x` e `y`, de -1 a 1. Zeros = parado.
    pub fn set(sticks: [f32; 4]) {
        for (to, v) in STICKS.iter().zip(sticks) {
            to.store(v.to_bits(), Relaxed);
        }
    }

    pub(super) fn any() -> bool {
        STICKS
            .iter()
            .any(|s| f32::from_bits(s.load(Relaxed)) != 0.0)
    }

    pub(super) fn state() -> State {
        let [a, b, c, d] =
            [0, 1, 2, 3].map(|i| (f32::from_bits(STICKS[i].load(Relaxed)) * 32767.0) as i16);
        State {
            packet: PACKET.fetch_add(1, Relaxed),
            pad: Gamepad {
                left: [a, b],
                right: [c, d],
                ..Gamepad::default()
            },
        }
    }
}

/// O jogador está no controle do personagem? Num menu ou numa cena, a mão é só um controle.
fn playing() -> bool {
    act::spot().playing(FOLLOWING.read().is_some(), WORLD.read().is_some())
}

/// A ação pedida por [`perform`], contando de 1.
static WANTED: AtomicU32 = AtomicU32::new(0);

/// Pede uma das [`rules::ACTIONS`], como se um gesto a tivesse feito. De qualquer thread, sem trava.
pub fn perform(action: &str) {
    if let Some(at) = rules::ACTIONS.iter().position(|a| *a == action) {
        WANTED.store(at as u32 + 1, Release);
    }
}

/// Os movimentos, só enquanto a câmera do jogador segue a cabeça.
fn moved(now: Instant, input: &InputState, mut rules: Seen) -> Option<Out> {
    let head = SLOT.read()?;
    if let Some(action) = WANTED.swap(0, AcqRel).checked_sub(1)
        && let Some(free) = rules.actions.iter_mut().find(|a| a.is_none())
    {
        *free = Some(action as usize);
    }
    let (gun, layout) = act::gun();
    let around = Around {
        item: act::item(),
        spot: act::spot(),
        fit: act::fit(),
        claimed: [0, 1].map(|h| REQUESTS.claimed(h) || rules.busy[h]),
        gun,
    };
    let mut moves = MOVES.lock().unwrap_or_else(PoisonError::into_inner);
    let moves = moves.as_mut()?;
    moves.rules = rules;
    moves.scheme = act::scheme();
    moves.see_keep(act::keep_weapon());
    moves.see_gun(layout);
    moves.see_body(act::seen());
    if let Some(stock) = act::stock() {
        moves.see_stock(stock);
    }
    moves.see_torso(BODY.read().and_then(|b| b.yaw()));
    let mut out = moves.step(now, head, input, &around);
    for (rule, hand) in out.told.into_iter().flatten() {
        rules::player(|p| p.fired(rule, hand));
    }
    for h in [0, 1] {
        out.pulse[h] = out.pulse[h].max(rules.pulse[h]);
        // Os dedos se preparam para o lugar da regra como para os do jogo.
        if rules.inside[h] {
            out.body[h] = out.body[h].or(Some(crate::fingers::Body::Grip));
        }
    }
    act::set_yaw(moves.yaw());
    act::support(out.support);
    SWINGS.fetch_add(out.struck.into(), Relaxed);
    if let Some(action) = out.action {
        act::ask(action);
    }
    for (hand, strength) in [Hand::Left, Hand::Right].into_iter().zip(out.pulse) {
        if strength > 0.0 {
            RUMBLE.pulse(hand, strength, PULSE);
        }
    }
    Some(out)
}

/// O controle de verdade (ou zerado) com o do headset. Sem headset na cabeça, o nosso fica parado, mas continua ligado:
/// tirá-lo faria o jogo pausar e reclamar.
fn joined(real: State) -> State {
    let mut pad = MAPPER.lock().unwrap_or_else(PoisonError::into_inner);
    let vr = match HANDS.read() {
        Some(mut input) => {
            let now = Instant::now();
            let playing = playing();
            let on_foot = playing && act::spot().rules_apply();
            let parts = (&pad.pulls, &pad.mapper);
            let rules = rules::player(|p| {
                let (head, fit) = (SLOT.read(), act::fit());
                p.see_torso(BODY.read().and_then(|b| b.yaw()));
                p.step(now, on_foot, head, &mut input, &fit, parts, &REQUESTS)
            })
            .unwrap_or_default();
            pad.pulls.rules = rules.triggers;
            pad.mapper.rules = rules.grips;
            pad.pulls.step(&mut input, &REQUESTS);
            pad.mapper.left_handed = act::fit().left_handed;
            pad.mapper.playing = playing;
            let mapped = pad.mapper.step(now, SLOT.read(), &input, &REQUESTS);
            // Um lateral tomado por outra parte não conta para os movimentos.
            let mut free = input;
            for (hand, taken) in free.hands.iter_mut().zip(pad.mapper.taken()) {
                hand.squeeze = if taken { 0.0 } else { hand.squeeze };
            }
            act::set_steering(pad.mapper.steering());
            // A mão no volante não saca, não golpeia e não abre o scanner.
            for (hand, steering) in free.hands.iter_mut().zip(pad.mapper.steering()) {
                if steering {
                    (hand.grip, hand.aim) = (None, None);
                }
            }
            let moved = playing.then(|| moved(now, &free, rules)).flatten();
            let (body, carrying) = moved
                .map(|out| (out.body, out.carrying))
                .unwrap_or_default();
            act::set_hints(body, carrying);
            let [left, right] = crate::holding();
            let busy = act::busy();
            FULL.mark([left || carrying[0] || busy, right || carrying[1] || busy]);
            act::set_by_parts(moved.is_some_and(|out| out.by_parts));
            let mut vr = moved.map_or(mapped, |out| out.apply(mapped));
            vr.buttons |= pad.mapper.asked();
            let wheel = vr.buttons & button::Y != 0;
            let since = *pad.wheel.get_or_insert(now);
            if !wheel {
                pad.wheel = None;
            }
            let open = wheel && now - since >= WHEEL_OPENS;
            let on_foot = moved.is_some() && !act::spot().in_vehicle();
            let pointing = right_stick(&mut vr, open, on_foot);
            act::set_wheel(wheel, pointing);
            if on_foot && !wheel {
                vr.left = walked(&mut pad.walk, &input, vr.left);
            }
            vr.buttons |= act::tapped();
            // O botão de recarregar vale como sempre. Com o scanner aberto, ele é outra coisa.
            let buttons = vr.buttons | real.pad.buttons;
            if buttons & button::X != 0 && buttons & button::LB == 0 {
                act::allow_reload();
            }
            let turns = on_foot && !wheel;
            snapped(&mut pad.snap, vr, turns)
        }
        None => {
            pad.mapper = Mapper::new(KEYS);
            pad.pulls = Pulls::new();
            rules::player(rules::Player::lost);
            act::set_by_parts(false);
            REQUESTS.forget_presses();
            Gamepad {
                buttons: act::tapped(),
                ..Gamepad::default()
            }
        }
    };
    READS.fetch_add(1, Relaxed);
    MOVED.fetch_add((vr != Gamepad::default()).into(), Relaxed);
    seen::note(vr.buttons, real.pad.buttons, pad.mapper.asked());
    if vr.right_trigger >= 128 && pad.last.right_trigger < 128 {
        act::set_pulled();
    }
    if vr != pad.last {
        (pad.last, pad.changes) = (vr, pad.changes.wrapping_add(1));
    }
    State {
        packet: real.packet.wrapping_add(pad.changes),
        pad: merge(real.pad, vr),
    }
}

/// Quanto o analógico anda para apontar um item da roda.
const POINTING: f32 = 0.4 * 32767.0;
/// Quanto o jogo espera, com Y seguro, para abrir a roda de armas.
const WHEEL_OPENS: Duration = Duration::from_millis(300);

/// O analógico direito, quando não é só virar. Na roda de armas o jogo escolhe com o esquerdo, mas o polegar esquerdo está no Y:
/// o direito faz o papel dele. A pé, quem olha para cima e para baixo é a cabeça: o analógico entortaria o horizonte.
/// Devolve se ele aponta algo na roda.
fn right_stick(pad: &mut Gamepad, wheel: bool, on_foot: bool) -> bool {
    if wheel {
        pad.left = std::mem::take(&mut pad.right);
        let [x, y] = pad.left.map(f32::from);
        return x.hypot(y) > POINTING;
    }
    if on_foot {
        pad.right[1] = 0;
    }
    false
}

/// O analógico de andar, a partir de para onde a pessoa olha ou a mão dele aponta.
fn walked(walk: &mut Walk, input: &InputState, stick: [i16; 2]) -> [i16; 2] {
    let Some(view) = WORLD.read() else {
        return stick;
    };
    let hand = input.hands[usize::from(act::fit().left_handed)].aim;
    let toward = match hand.filter(|_| act::walk_by_hand()) {
        Some(aim) => view.place(aim, &crate::axes()).rotation,
        None => view.camera.rotation,
    };
    walk.step(&crate::axes(), view.aim, toward, stick)
}

/// O giro em passos, se escolhido. `playing` = a pé, com a câmera do jogador; num menu ou veículo, o analógico é só um analógico.
fn snapped(snap: &mut Snap, mut pad: Gamepad, playing: bool) -> Gamepad {
    if !playing || act::turn_step() == 0.0 {
        snap.pause();
        return pad;
    }
    act::turn(snap.step(&mut pad));
    pad
}

/// No lugar de `GetForegroundWindow`: leva o endereço de volta e o RSI de quem chamou.
#[unsafe(naked)]
unsafe extern "system" fn foreground() -> usize {
    std::arch::naked_asm!("mov rcx, [rsp]", "mov rdx, rsi", "jmp {}", sym foreground_for)
}

/// Com o headset na cabeça, os botões valem mesmo que outra janela esteja na frente no monitor. Só para quem entrega
/// os botões: o resto do jogo continua sabendo a verdade.
unsafe extern "system" fn foreground_for(back: u64, input: *const u8) -> usize {
    let t = target();
    let ours = back.wrapping_sub(t.base) == u64::from(t.layout.foreground_return);
    // SAFETY: neste ponto do código, conferido byte a byte, RSI é o objeto cuja janela o jogo lê logo em seguida.
    let game = || unsafe { input.add(WINDOW).cast::<usize>().read() };
    let window = guarded(|| (ours && HANDS.read().is_some()).then(game));
    #[cfg(debug_assertions)]
    let window = window.or_else(|| (ours && pushed::any()).then(game));
    match window {
        Some(window) if window != 0 => window,
        // SAFETY: função do Windows, sem argumentos.
        _ => unsafe { (t.foreground)() },
    }
}

extern "system-unwind" fn can_rumble(index: u32) -> bool {
    SEARCHES.fetch_add(1, Relaxed);
    (target().can_rumble)(index) || index == INDEX && ENABLED.load(Acquire)
}

extern "system-unwind" fn rumble(sink: *const u8, low: f32, high: f32) -> u32 {
    let result = (target().rumble)(sink, low, high);
    let ours = guarded(|| {
        // SAFETY: o objeto é de quem chamou, que lê este mesmo campo.
        let index = unsafe { sink.add(RUMBLE_INDEX).cast::<u32>().read_unaligned() };
        (index == INDEX).then(|| {
            RUMBLES.fetch_add(u32::from(low > 0.0 || high > 0.0), Relaxed);
            // O motor forte de um controle comum fica na mão que não é a da arma.
            let left_handed = act::fit().left_handed;
            RUMBLE.set(if left_handed {
                [high, low]
            } else {
                [low, high]
            });
        })
    });
    if ours.is_some() { DONE } else { result }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_right_stick_picks_on_the_wheel_and_never_tilts_the_view() {
        let pushed = Gamepad {
            left: [0, 9000],
            right: [-20000, 20000],
            ..Gamepad::default()
        };
        let mut pad = pushed;
        assert!(right_stick(&mut pad, true, true));
        assert_eq!((pad.left, pad.right), ([-20000, 20000], [0, 0]));
        let mut pad = pushed;
        assert!(!right_stick(&mut pad, false, true));
        assert_eq!((pad.left, pad.right), ([0, 9000], [-20000, 0]));
        // Num menu ou num veículo o analógico é o do jogo.
        let mut pad = pushed;
        assert!(!right_stick(&mut pad, false, false));
        assert_eq!(pad, pushed);
    }
}
