//! Um "jogo" de mentira: um bloco de memória que chama os mesmos ponteiros e funções, e as trocas de verdade por cima.
#![cfg(all(windows, target_arch = "x86_64"))]

use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::sync::{Mutex, MutexGuard, PoisonError};

use mb_cyberpunk_hands::hook::{install, turn_off, turn_on};
use mb_cyberpunk_hands::layout::{self, Code, Layout, WINDOW};
use mb_cyberpunk_hands::pad::{State, button};
use mb_cyberpunk_rtti::memory::ProcessMemory;
use mb_vr::InputState;
use mb_vr::hands::{HANDS, RUMBLE};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn VirtualAlloc(at: *const c_void, len: usize, kind: u32, protection: u32) -> *mut c_void;
}

const READ: u32 = 0x1000;
const DELIVER: u32 = 0x1100;
const OTHER: u32 = 0x1200;
const CAN: u32 = 0x1300;
const RUMBLE_AT: u32 = 0x1400;
const IAT_STATE: u32 = 0x2000;
const IAT_WINDOW: u32 = 0x2008;
const VT_RAY: u32 = 0x2100;

/// O controle de verdade: 0 = ausente.
static REAL: AtomicU32 = AtomicU32::new(0);
static SHAKEN: AtomicU32 = AtomicU32::new(0);

unsafe extern "system" fn real_state(_: u32, out: *mut State) -> u32 {
    let buttons = REAL.load(SeqCst);
    if buttons == 0 {
        return 1167;
    }
    // SAFETY: o teste passa uma estrutura dele.
    unsafe {
        (*out).packet = 10;
        (*out).pad.buttons = buttons as u16;
    }
    0
}

unsafe extern "system" fn real_window() -> usize {
    0x99
}

extern "system" fn real_can(_: u32) -> bool {
    REAL.load(SeqCst) != 0
}

extern "system" fn real_rumble(_: *const u8, _: f32, _: f32) -> u32 {
    SHAKEN.fetch_add(1, SeqCst);
    2
}

struct Game {
    base: u64,
    layout: &'static Layout,
}

/// As trocas são uma só por processo: um teste de cada vez.
fn alone() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    let g = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    turn_off().unwrap();
    HANDS.publish(None);
    REAL.store(0, SeqCst);
    g
}

impl Game {
    fn new() -> Self {
        // SAFETY: bloco novo, com permissão para tudo; o processo de teste nunca o libera.
        let base = unsafe { VirtualAlloc(std::ptr::null(), 0x4000, 0x3000, 0x40) }.addr() as u64;
        assert_ne!(base, 0);
        let put = |rva: u32, bytes: &[u8]| {
            let to = std::ptr::with_exposed_provenance_mut::<u8>((base + u64::from(rva)) as usize);
            // SAFETY: dentro do bloco.
            unsafe { to.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len()) };
        };
        put(READ, &[0xCC; 0x800]);
        // call [rip+x] pelo ponteiro de importação
        let call = |at: u32, iat: u32| [&[0xFF, 0x15][..], &(iat - at - 6).to_le_bytes()].concat();
        // sub rsp,28h / call [GetState] / add rsp,28h / ret
        let mut code = vec![0x48, 0x83, 0xEC, 0x28];
        code.extend(call(READ + 4, IAT_STATE));
        code.extend([0x48, 0x83, 0xC4, 0x28, 0xC3]);
        put(READ, &code);
        // push rsi / sub rsp,20h / mov rsi,rcx / call [GetForegroundWindow] / add rsp,20h / pop rsi / ret
        for at in [DELIVER, OTHER] {
            let mut code = vec![0x56, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x8B, 0xF1];
            code.extend(call(at + 8, IAT_WINDOW));
            code.extend([0x48, 0x83, 0xC4, 0x20, 0x5E, 0xC3]);
            put(at, &code);
        }
        // nop de 5 bytes / mov rax, função / jmp rax
        for (at, to) in [
            (CAN, real_can as *const () as u64),
            (RUMBLE_AT, real_rumble as *const () as u64),
        ] {
            let mut code = vec![0x0F, 0x1F, 0x44, 0, 0, 0x48, 0xB8];
            code.extend(to.to_le_bytes());
            code.extend([0xFF, 0xE0]);
            put(at, &code);
        }
        put(IAT_STATE, &(real_state as *const () as u64).to_le_bytes());
        put(IAT_WINDOW, &(real_window as *const () as u64).to_le_bytes());

        let code = |rva, len| {
            let mut c = Code {
                name: "teste",
                rva,
                len,
                sha256: "",
            };
            let hash = layout::hash(&ProcessMemory, base, &c).unwrap();
            c.sha256 = Box::leak(hash.into_boxed_str());
            c
        };
        let layout = Box::leak(Box::new(Layout {
            name: "teste",
            timestamp: 0,
            read_pad: code(READ, 15),
            has_pad: code(READ, 15),
            deliver: code(DELIVER, 20),
            can_rumble: code(CAN, 17),
            rumble: code(RUMBLE_AT, 17),
            iat_get_state: IAT_STATE,
            iat_foreground: IAT_WINDOW,
            foreground_return: DELIVER + 14,
            shoot: code(CAN, 17),
            find_value: code(CAN, 17),
            pose: code(CAN, 17),
            create_item: code(CAN, 17),
            copy_order: code(CAN, 17),
            place: code(CAN, 17),
            loose_reads: [(); 5].map(|()| code(CAN, 17)),
            vt_ray: VT_RAY,
        }));
        layout::check(&ProcessMemory, base, layout).unwrap();
        Self { base, layout }
    }

    fn on(&self) {
        // SAFETY: o bloco tem as funções com as assinaturas certas e nunca é liberado.
        unsafe { install(self.base, Ok(self.layout)) }.unwrap();
    }

    fn function<T: Copy>(&self, rva: u32) -> T {
        let at = (self.base + u64::from(rva)) as usize;
        // SAFETY: `T` é a assinatura do que `new` escreveu ali.
        unsafe { std::mem::transmute_copy(&at) }
    }

    fn read(&self, index: u32) -> Option<State> {
        let f: extern "system" fn(u32, *mut State) -> u32 = self.function(READ);
        let mut state = State::default();
        (f(index, &mut state) == 0).then_some(state)
    }

    fn window(&self, rva: u32) -> usize {
        let f: extern "system" fn(*const u8) -> usize = self.function(rva);
        let mut object = [0usize; WINDOW / 8 + 1];
        object[WINDOW / 8] = 0x77;
        f(object.as_ptr().cast())
    }

    fn rumble(&self, index: u32, low: f32, high: f32) -> u32 {
        let f: extern "system" fn(*const u8, f32, f32) -> u32 = self.function(RUMBLE_AT);
        let mut sink = [0u32; 8];
        sink[6] = index;
        f(sink.as_ptr().cast(), low, high)
    }
}

fn press_a() {
    let mut input = InputState::default();
    input.hands[1].primary = true;
    HANDS.publish(Some(input));
}

#[test]
fn the_hands_are_the_first_pad() {
    let _g = alone();
    let game = Game::new();
    assert_eq!(game.read(0), None);
    game.on();
    let still = game.read(0).unwrap();
    assert_eq!(
        still.pad,
        Default::default(),
        "sem headset: ligado e parado"
    );
    assert_eq!(game.read(1), None);
    press_a();
    let pressed = game.read(0).unwrap();
    assert_eq!(pressed.pad.buttons, button::A);
    assert_ne!(pressed.packet, still.packet);
    REAL.store(button::B.into(), SeqCst);
    press_a();
    assert_eq!(game.read(0).unwrap().pad.buttons, button::A | button::B);
    turn_off().unwrap();
    assert_eq!(game.read(0).unwrap().pad.buttons, button::B);
    REAL.store(0, SeqCst);
    assert_eq!(game.read(0), None, "com um controle de verdade, tudo sai");
}

#[test]
fn turned_off_the_pad_stays_there_doing_nothing() {
    let _g = alone();
    let game = Game::new();
    game.on();
    press_a();
    assert_eq!(game.read(0).unwrap().pad.buttons, button::A);
    turn_off().unwrap();
    press_a();
    assert_eq!(game.read(0), Some(State::default()));
    REAL.store(button::B.into(), SeqCst);
    assert_eq!(game.read(0).unwrap().pad.buttons, button::B);
    REAL.store(0, SeqCst);
    game.on();
    press_a();
    assert_eq!(game.read(0).unwrap().pad.buttons, button::A);
    turn_off().unwrap();
    layout::check(&ProcessMemory, game.base, game.layout).unwrap();
}

#[test]
fn only_the_button_delivery_ignores_the_window_in_front() {
    let _g = alone();
    let game = Game::new();
    game.on();
    assert_eq!(game.window(DELIVER), 0x99, "sem o headset, vale a verdade");
    press_a();
    assert_eq!((game.window(DELIVER), game.window(OTHER)), (0x77, 0x99));
    turn_off().unwrap();
    assert_eq!(game.window(DELIVER), 0x99);
}

#[test]
fn the_game_shakes_the_hands() {
    let _g = alone();
    let game = Game::new();
    game.on();
    let can: extern "system" fn(u32) -> bool = game.function(CAN);
    assert_eq!((can(0), can(1)), (true, false));
    let before = SHAKEN.load(SeqCst);
    assert_eq!(game.rumble(0, 0.5, 0.25), 1);
    assert_eq!(RUMBLE.read(), [0.5, 0.25]);
    assert_eq!(game.rumble(1, 1.0, 1.0), 2);
    assert_eq!(RUMBLE.read(), [0.5, 0.25]);
    assert_eq!(
        SHAKEN.load(SeqCst),
        before + 2,
        "o controle de verdade também recebe"
    );
    turn_off().unwrap();
    assert_eq!(RUMBLE.read(), [0.0, 0.0]);
    assert!(!can(0));
    assert_eq!(game.rumble(0, 1.0, 1.0), 2);
    assert_eq!(RUMBLE.read(), [0.0, 0.0]);
}

#[test]
fn another_program_changes_nothing() {
    let _g = alone();
    assert!(turn_on().unwrap_err().contains("versão desconhecida"));
    let game = Game::new();
    // SAFETY: sem formato, nada é tocado.
    let error = unsafe { install(game.base, Err("motivo".into())) };
    assert_eq!(error, Err("motivo".into()));
    assert_eq!(game.read(0), None);
}
