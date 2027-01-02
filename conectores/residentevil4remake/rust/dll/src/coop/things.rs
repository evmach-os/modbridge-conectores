//! O que os dois jogos dividem do mundo: trancas, alavancas e quebra-cabeças resolvidos, e os itens-chave. Cada coisa tem
//! no jogo um número que é o mesmo em qualquer computador, e vale em qualquer lugar do mapa. O saque e o dinheiro ficam de fora: cada
//! jogo entrega os seus. As caixas quebram para todos, e cada um acha dentro o que é seu.
//!
//! As portas comuns se fecham sozinhas atrás de quem passa, e por isso não são marcas: quem decide cada uma é o jogo em que ela se abriu
//! ([`mb_coop::doors`]).

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use mb_coop::doors::{self, Doors, NEAR_M, Seen, Stays, Told};
use mb_coop::herd::Herd;
use mb_coop::locks::{self, Locks, Rule};
use mb_coop::turns::{Roster, spent};
use mb_coop::{Act, Mark};
use mb_loader::memory::{Memory, ProcessMemory};
use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::list::{array, by_number, by_number_part};
use mb_re_types::name::number;
use mb_re_types::object::{Family, Four, Kinds, Slot, function, some};
use mb_re_types::virtuals;
use mb_re_types::words::Words;

use super::lairs;

type GetStatic = extern "system-unwind" fn(Object) -> Object;
type Get = extern "system-unwind" fn(Object, Object) -> Object;
type Number = extern "system-unwind" fn(Object, Object) -> i32;
type SetMark = extern "system-unwind" fn(Object, Object, i32, u8);
type SetHash = extern "system-unwind" fn(Object, Object, u32);
type Is = extern "system-unwind" fn(Object, Object) -> bool;
type SetNumber = extern "system-unwind" fn(Object, Object, i32);
type IsItem = extern "system-unwind" fn(Object, i32) -> bool;
type Do = extern "system-unwind" fn(Object, Object);
type Take = extern "system-unwind" fn(Object, Object, Object) -> bool;
type SwitchBy = extern "system-unwind" fn(Object, Object, bool, Object, Object);
type Real = extern "system-unwind" fn(Object, Object) -> f32;
type GetFour = extern "system-unwind" fn(*mut Four, Object, Object) -> *mut Four;
type Open = extern "system-unwind" fn(Object, Object, i32, bool);
type FindBy = extern "system-unwind" fn(Object, u32) -> Object;
type Switch = extern "system-unwind" fn(Object, Object, bool);
type From = extern "system-unwind" fn(Object, Object, *const Four);
type Cause = extern "system-unwind" fn(Object, Object, i32, Object, i32);
type Plays = extern "system-unwind" fn(Object, Object, Object, Object, Object);

/// Como uma peça fica feita à vista de quem não a fez. Ligar a marca não basta: ela apaga o botão da peça, e uma porta marcada que não se
/// moveu prende a pessoa sem saída. Cada caminho é o que o próprio jogo usa quando a pessoa a faz, ou quando carrega um save em que ela já
/// está feita (lido no código de cada classe).
#[derive(Clone, Copy, Debug, PartialEq)]
enum How {
    /// Ela ouve a marca, ou olha para ela a cada quadro, e muda sozinha. Ou não é uma passagem, e quem olha a marca é outra peça.
    Flag,
    /// O passo (`RoutineType`) em que o jogo a põe.
    Step(&'static str),
    /// A animação (`PortrayalSettings`) que o jogo toca nela.
    Play(&'static str),
    /// A ação que o movimento de quem a usa manda à peça. Quem diz que ela está feita é o passo, e não a marca: a marca só vem depois de a
    /// pessoa passar, e quer dizer que a porta já se fechou atrás dela.
    Act(i32),
    /// O passo, e antes dele a troca da peça inteira pela quebrada (`setDisplayAfter`): nela, quem troca é o golpe, e não o passo.
    Shown(&'static str),
    /// A função da própria peça que a deixa feita, com o movimento e o som. Vem antes da marca: com ela ligada, algumas não fazem nada.
    Call(&'static str),
    /// Duas animações dela, uma depois da outra: o quebra-cabeça resolvido, cujo passo mexeria em peças que aqui ninguém pôs.
    Both(&'static str, &'static str),
    /// A medalha do pedido: o tiro também conta para o pedido daqui, pelo aviso que o jogo dá.
    Count,
    /// A porta das duas alavancas: presa aberta.
    Hold,
    /// Um bicho em que a marca também se liga quando ele foge (`updateRun`, `updateMove`): morto é só quem está neste passo.
    Dies(&'static str),
    /// O portão grande: o movimento dele, para o lado para onde o amigo o abriu ([`super::gates`]).
    Swing,
    /// A carroça e a estante que se empurram: a animação com este nome, e a passagem aberta também para os inimigos.
    Roll(&'static str),
    /// A estante que cai: as ações que o movimento de quem a derruba manda, e com a marca ligada.
    Topple,
    /// A estante que se empurra para tapar a janela: o movimento dela, e no fim o passo em que tapa.
    Shove(&'static str, &'static str),
    /// O alçapão com tábuas pregadas: elas saem, e ele se abre.
    Unboard,
    /// Não há como mudá-la à vista. Ela fica como está, com o botão ou os golpes valendo, e aparece feita quando o jogo a carregar de novo.
    Later,
}
use How::{
    Act as Acts, Both, Call, Count, Dies, Flag, Hold, Later, Play, Roll, Shove, Shown, Step, Swing,
    Topple, Unboard,
};

/// A ação "abre" de `GmMotionDoor.executeFSMAction`.
const OPENS: i32 = 10;

/// A ação "já se passa por cima" das estantes que caem.
const CLEARS: i32 = 0;
/// O movimento da estante empurrada acaba bem antes disto, e ela o espera parada no fim dele.
const SHOVED: Duration = Duration::from_secs(4);

/// O que, feito uma vez, está feito para todos.
const ONCE: &[(&str, How)] = &[
    ("GmAbyssBlastWall", Step("Break")),
    ("GmAppearanceDoor", Step("Open")),
    ("GmAttachWindowBoard", Step("Set")),
    ("GmAtticAccessDoor", Play("Fsm_End")),
    ("GmAtticLid", Step("Open")),
    ("GmAutoDoor", Flag),
    ("GmBarvatorGate", Flag),
    ("GmBarricadeShelf", Shove("Execute", "Barricade")),
    ("GmBigDoor", Swing),
    ("GmBlastFurnaceCoverOpenLever", Flag),
    ("GmBlastFurnaceLever", Flag),
    ("GmBlastRock", Shown("Break")),
    ("GmBlastWall", Flag),
    // As medalhas azuis e os bonecos do castelão: cada tiro conta para todos.
    ("GmBlueCoin", Count),
    ("GmBreakDoor", Later),
    // Nela a marca é a de quebrada.
    ("GmBreakFallenShelf", Call("MotionBreakSet")),
    ("GmBreakMove", Flag),
    ("GmBreakWall", Later),
    // A que os inimigos usam, destruída com um tiro.
    ("GmCatapult", Flag),
    ("GmCesspoolLid", Step("Close")),
    ("GmCesspoolStick", Step("Break")),
    ("GmCh1d3z0Generator", Flag),
    ("GmCh1d3z0Nest", Step("Break")),
    ("GmChain", Flag),
    // Os bichos: morto num jogo, morto em todos, e cada um acha o que ele deixa.
    ("GmChicken", Step("Die")),
    ("GmChurchEmblemHolder", Step("Moved")),
    ("GmCorrelatedShutterBase", Flag),
    ("GmCrank", Flag),
    ("GmCrestDoorPadlock", Flag),
    ("GmCrestPuzzleDoor", Step("Opened")),
    ("GmCrow", Dies("Die")),
    ("GmDialLock", Flag),
    ("GmDogCaughtInTrap", Flag),
    ("GmDoorLockBase", Flag),
    ("GmDoorPryopen", Play("End")),
    // Do Leon com a Ashley: neste passo o jogo a põe no fim do movimento, sem os dois.
    ("GmDoubleInteract", Step("Cleared")),
    ("GmDrawbridge", Later),
    ("GmFallChandelier", Step("Fall")),
    ("GmFallPicture", Play("Fall")),
    ("GmFallTopBoard", Call("startMotion")),
    ("GmFallenShelf", Topple),
    // O da torre da vila: inteiro num jogo e caído no outro, os dois deixavam de ver a mesma torre.
    ("GmFallingFloorDown", Play("Fall")),
    // A porta do celeiro que o inimigo do martelo arromba: ela espera por ele, e aqui ele é só uma cópia.
    ("GmFatBreak", Step("Break")),
    ("GmFish", Step("Die")),
    ("GmFlagLever", Flag),
    ("GmFloorBoard", Unboard),
    ("GmFoldableLadder", Flag),
    ("GmFreezingShowerPipe", Flag),
    ("GmHeptaPuzzle", Step("Cleared")),
    ("GmHitWall", Step("Break")),
    // A manivela: no fim da volta, e o que ela move vai junto. A que volta sozinha nunca fica feita.
    ("GmHoldHandle", Call("setForceProcessMax")),
    ("GmHoneyCombPuzzle", Flag),
    // O canil: os cães saem para todos.
    ("GmKennel", Call("breakCage")),
    ("GmLever", Flag),
    ("GmLockWall", Flag),
    // O que se abre quando outras peças estão feitas, como a grade do unicórnio.
    ("GmManualMoveControllerBase", Step("Move")),
    ("GmMonitorRoomControlDevice", Flag),
    ("GmMotionDoor", Acts(OPENS)),
    ("GmMotionHatch", Play("Fsm_Open")),
    ("GmMouse", Dies("Die")),
    ("GmOneShotDialLock", Flag),
    ("GmPedestalLinkedDoor", Flag),
    ("GmPowerSupplyLever", Flag),
    // A carroça do caminho do lago e a estante da casa do alçapão.
    ("GmPushMove", Roll("Move")),
    ("GmPutItemsPedestal", Flag),
    ("GmPuzzleAmida", Flag),
    ("GmPuzzleBooks", Both("Correct", "Corrected")),
    ("GmPuzzleChair2Control", Play("StartCorrect")),
    ("GmPuzzleCrystalBall", Flag),
    ("GmPuzzleLantern", Flag),
    ("GmPuzzleLantern2", Both("Correct", "Correct2")),
    ("GmPuzzleStainedGlass", Flag),
    ("GmRailCarBarricade", Call("onBreak")),
    // A agulha do trilho, em que se atira: a marca diz que ela está para o lado certo. No errado, o vagonete acaba em fim de jogo.
    ("GmRailSwitch", Call("ChangeSuccessSwitch")),
    ("GmShieldPuzzle", Call("makeFinish")),
    ("GmShiftStage", Flag),
    ("GmShootPicture", Step("Break")),
    ("GmShutterItemInsertionPoint", Flag),
    ("GmSimpleGate", Flag),
    ("GmSlideGate", Flag),
    ("GmSrRamon", Flag),
    ("GmStainedGlassShutter", Step("Open")),
    ("GmStandFallenShelf", Topple),
    ("GmStonePiecePuzzle", Flag),
    ("GmStrikeRock", Call("forceBreak")),
    ("GmSwitchLever", Flag),
    ("GmSwordShutter", Flag),
    ("GmSwordWall", Flag),
    ("GmThumbTurn", Flag),
    ("GmTimingShutter", Hold),
    ("GmUnlockPuzzle", Flag),
    ("GmUseItem", Flag),
    ("GmUseItemGate", Flag),
    ("GmVillageShrine", Step("Moved")),
    ("GmWallClock", Step("Clear")),
    ("GmWeighingWeight", Step("Break")),
    ("GmWindmill", Step("Break")),
    ("GmWindow", Call("forceBroken")),
    ("GmWindowBoard", Flag),
];

/// Dessas, as que são uma passagem que se abre: só delas a pessoa é avisada.
fn is_door(kind: &str) -> bool {
    const WORDS: [&str; 5] = ["Door", "Gate", "Shutter", "Hatch", "ThumbTurn"];
    WORDS.iter().any(|w| kind.contains(w))
}

/// O que guarda itens: quebra ou abre para todos na hora, e cada um pega do seu jogo o que havia dentro. O baú de guardar as coisas da
/// pessoa (`GmItemBox`) não entra. É tanto que ninguém é avisado.
const HOLDERS: &[&str] = &[
    "GmWoodBoxBase",
    "GmBreakObj",
    "GmChimeraHeadCase",
    "GmCubeCase",
    "GmGlassBox",
    "GmGrateBox",
    "GmKeyItemCase",
    "GmLocker",
    "GmLowChest",
    "GmMedalLocker",
    "GmOpenBox",
    "GmSafeBox",
    "GmShelves",
    // O que se derruba com um tiro e solta um item, como os ninhos de pássaro e o que fica pendurado.
    "GmShootObj",
    "GmShootObj_ItemFollowJoint",
    "GmSimpleBreak",
];

/// A armadilha que se gasta uma vez: quem a desarma ou cai nela a gasta para todos. Nos outros jogos ela só fica gasta, sem estouro nem
/// mordida: o golpe já valeu no jogo de quem estava nela.
///
/// De fora, de propósito: o que liga e desliga sozinho (`GmLaserTrap`, `GmWallTrap`, `GmDrillTrap`, `GmIceAxeTrapControll`), a cena de uma
/// pessoa só (`GmQTELaserTrap` e as filhas) e a
/// armadilha do piso que derruba quem pisa (`GmFallingFloorTrap`, `GmFallingFloorTrap2`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Trap {
    Mine,
    Bear,
    /// O barril vermelho. Ele não tem marca, e nos trilhos do vagonete quem não o estoura morre nele.
    Drum,
}

/// As armadilhas que se gastam, e em que passos (`RoutineType`) cada uma já está gasta. Escondida não é gasta: o jogo ainda não a pôs ali.
const TRAPS: &[(&str, Trap)] = &[
    ("GmSensorBomb", Trap::Mine),
    ("GmLegHoldTrap", Trap::Bear),
    ("GmOilDrum", Trap::Drum),
];

impl Trap {
    fn is_spent(self, step: i32) -> bool {
        match self {
            // Estourando, desarmada, feito.
            Self::Mine => matches!(step, 1 | 3 | MINE_DONE),
            // Fechando e fechada.
            Self::Bear => matches!(step, 2 | 3),
            // Estourando, desfeito.
            Self::Drum => matches!(step, 1 | DRUM_GONE),
        }
    }
}

const MINE_DONE: i32 = 4;
const DRUM_GONE: i32 = 2;

/// O que se divide.
#[derive(Clone, Copy)]
struct Kind {
    door: bool,
    trap: Option<Trap>,
    how: Way,
}

/// [`How`], com as funções da classe.
#[derive(Clone, Copy)]
enum Way {
    Flag,
    Step(SetNumber, i32),
    Shown(Switch, SetNumber, i32),
    Play(Slot, &'static str),
    Both(Slot, [&'static str; 2]),
    Count {
        all: GetStatic,
        tell: Cause,
        id: Get,
    },
    Hold(Switch),
    Act {
        run: SetNumber,
        step: Number,
        which: i32,
    },
    Call(Do),
    Dies {
        set: SetNumber,
        step: Number,
        dead: i32,
    },
    Swing,
    Roll {
        play: SetHash,
        clear: From,
        by: Slot,
        motion: u32,
    },
    Topple(SetNumber),
    Shove {
        play: SetHash,
        motion: u32,
        set: SetNumber,
        step: i32,
    },
    Unboard(Slot),
    Later,
}

impl Way {
    /// O bicho `part` está morto? `None`: não é um bicho destes.
    fn is_dead(self, c: Object, part: Object) -> Option<bool> {
        match self {
            Way::Dies { step, dead, .. } => Some(step(c, part) == dead),
            _ => None,
        }
    }
}

/// A função que põe a peça num passo, e o número desse passo.
fn step_of(types: &Db, class: &str, name: &str) -> Option<(SetNumber, i32)> {
    let all = types.constants(&format!("{class}.RoutineType"));
    let step = all.iter().find(|(n, _)| n == name).map(|(_, step)| *step)?;
    // SAFETY: a assinatura é a que o banco diz, no formato do motor.
    let set = unsafe { function(types, class, "set_Routine", &[]) }.ok()?;
    Some((set, step as i32))
}

/// As animações (`PortrayalSettings`) de uma peça.
fn port_of(types: &Db, class: &str) -> Option<Slot> {
    let names = ["_Port", "_Portrayal"];
    names.iter().find_map(|n| Slot::of(types, class, n).ok())
}

/// O aviso "uma medalha foi atingida" (`GmBlueCoin.onHitDamage`).
const COIN_HIT: i32 = 0x1d;

impl How {
    /// O que faltar no banco deixa a peça como está: nunca meio feita.
    fn find(self, types: &Db, class: &str) -> Way {
        self.look(types, class).unwrap_or_else(|| {
            super::tell(&format!("{class}: não achei como fazê-la à vista"));
            Way::Later
        })
    }

    fn look(self, types: &Db, class: &str) -> Option<Way> {
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        unsafe {
            match self {
                Flag => Some(Way::Flag),
                Step(name) => step_of(types, class, name).map(|(set, step)| Way::Step(set, step)),
                Shown(name) => (function(types, class, "setDisplayAfter", &[]).ok())
                    .zip(step_of(types, class, name))
                    .map(|(show, (set, step))| Way::Shown(show, set, step)),
                Play(name) => port_of(types, class).map(|port| Way::Play(port, name)),
                Both(one, two) => port_of(types, class).map(|port| Way::Both(port, [one, two])),
                Count => {
                    const ALL: &str = "chainsaw.GameOccurrenceManager";
                    let by = [
                        "chainsaw.GameOccurrenceType",
                        "chainsaw.IGameOccurrenceIdentifier",
                        "System.Int32",
                    ];
                    (function(types, ALL, "get_Instance", &[]).ok())
                        .zip(function(types, ALL, "cause", &by).ok())
                        .zip(function(types, class, "get_ID", &[]).ok())
                        .map(|((all, tell), id)| Way::Count { all, tell, id })
                }
                Hold => (function(types, class, "set_KeepOpen", &[]).ok()).map(Way::Hold),
                Acts(which) => (function(types, class, "executeFSMAction", &[]).ok())
                    .zip(function(types, class, "get_Routine", &[]).ok())
                    .map(|(run, step)| Way::Act { run, step, which }),
                Call(name) => function(types, class, name, &[]).ok().map(Way::Call),
                Dies(name) => step_of(types, class, name)
                    .zip(function(types, class, "get_Routine", &[]).ok())
                    .map(|((set, dead), step)| Way::Dies { set, step, dead }),
                Swing => Some(Way::Swing),
                Roll(name) => (function(types, class, "setGmMotion", &[]).ok())
                    .zip(function(types, class, "moveEffectorShape", &[]).ok())
                    .zip(Slot::of(types, class, "_Move").ok())
                    .map(|((play, clear), by)| Way::Roll {
                        play,
                        clear,
                        by,
                        motion: number(name),
                    }),
                Topple => (function(types, class, "executeFSMAction", &[]).ok()).map(Way::Topple),
                Shove(name, end) => (function(types, class, "setShelfMotion", &[]).ok())
                    .zip(step_of(types, class, end))
                    .map(|(play, (set, step))| Way::Shove {
                        play,
                        motion: number(name),
                        set,
                        step,
                    }),
                Unboard => Slot::of(types, class, "_Port").ok().map(Way::Unboard),
                Later => Some(Way::Later),
            }
        }
    }
}

/// As peças da lista que este jogo não tem, ou que não se sabe refazer nele.
#[cfg(test)]
pub fn lacks(types: &Db) -> Vec<&'static str> {
    let class = |n: &str| format!("chainsaw.{n}");
    let lost = |(n, how): &&(&str, How)| {
        how.look(types, &class(n)).is_none() || Family::of(types, &class(n)).is_err()
    };
    ONCE.iter().filter(lost).map(|(n, _)| *n).collect()
}

/// Os que fogem de quem chega perto: o passo em que estão, o da fuga, e a função que os assusta.
const HERDS: [&str; 3] = ["GmCrow", "GmChicken", "GmFish"];

#[derive(Clone, Copy)]
struct Beast {
    step: Number,
    runs: i32,
    flee: From,
}

impl Beast {
    fn find(types: &Db, class: &str) -> Result<Self, String> {
        let all = types.constants(&format!("{class}.RoutineType"));
        let runs = all.iter().find(|(n, _)| n == "Run").map(|(_, n)| *n as i32);
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        unsafe {
            Ok(Self {
                step: function(types, class, "get_Routine", &[])?,
                runs: runs.ok_or_else(|| format!("{class}: não achei a fuga"))?,
                flee: function(types, class, "runFrom", &[])?,
            })
        }
    }
}

/// O tipo de coisa, nos três bits de cima do número (`ContextID.EntityCategory`).
const GIMMICK: u32 = 1;
const ITEM: u32 = 2;
const DYNAMIC: u32 = 5;

/// Uma marca que a sala aceita mesmo sem o lugar dela estar carregado.
pub fn is_from_elsewhere(id: u32) -> bool {
    matches!(id >> 29, GIMMICK | DYNAMIC)
}

pub struct Calls {
    code: Number,
    find: FindBy,

    gimmicks: GetStatic,
    moving: Slot,
    core_id: Get,
    core_context: Get,
    parts: Slot,
    flag: Is,
    set_flag: SwitchBy,
    about: Get,
    set_note: SetMark,
    /// A peça já leu o que o save diz dela. Antes disso ela responde qualquer coisa.
    is_set: Is,
    far_flag: Is,
    doors: Kinds<Leaf>,
    gates: super::gates::Calls,
    /// O que leva gente dentro ([`super::boats`]).
    boats: Kinds<()>,
    /// O que só um usa de cada vez.
    pub(super) seats: Result<super::seats::Calls, String>,
    /// O que vai e volta ([`super::lifts`]).
    pub(super) lifts: Result<super::lifts::Calls, String>,
    /// O que guarda um inimigo à espera.
    lairs: Result<lairs::Calls, String>,
    /// Sem isto, um inimigo levado por outro jogo pode deixar a escada fechada.
    pub(super) ladders: Result<super::ladders::Calls, String>,
    /// Sem isto, os bichos fogem só no jogo de quem os assustou.
    beasts: Option<Kinds<Beast>>,
    shared: Kinds<Kind>,
    mine: Number,
    set_mine: SetNumber,
    drum: Number,
    set_drum: SetNumber,
    bear: Number,
    close_bear: Do,
    everything: Slot,
    value: Real,
    side: Number,
    open: Open,
    close: Do,
    /// A tranca: uma regra sobre as marcas da história. A chave, usada, liga a marca que ela olha.
    locked: Is,
    /// O que prende a porta por um lado só (barra, trinco), e o número de "ainda não está ali" na tabela da classe.
    bar: Slot,
    bars: Family,
    bar_sleeps: i16,
    /// "Tem alguém passando": a porta o apaga a cada quadro e, enquanto o vê ligado, recomeça a contar o tempo de se fechar.
    passing: Slot,
    body: Get,
    transform: Get,
    place: GetFour,
    /// O contexto de uma coisa do cenário, e se ela é uma porta comum.
    contexts: Kinds<bool>,
    set_far_flag: Switch,
    rules: Rules,
    words: Words,
    play: Plays,
    /// A porta que alguém de fora abre pela marca, e que a tranca de outra olha.
    others_door: Family,

    items: GetStatic,
    /// Todos os itens da partida, pelo número: é o que `collectDropItem` copia.
    all_items: Slot,
    item: Number,
    count: Number,
    deleted: Is,
    delete: Do,
    item_contexts: Family,
    is_key: IsItem,
    make: Get,
    head: Get,
    keys: Get,
    pick_up: Take,
}

impl Calls {
    pub fn find(types: &Db) -> Result<Self, String> {
        const DOOR: &str = "chainsaw.GmDoor";
        const BASE: &str = "chainsaw.GmBase";
        const FAR: &str = "chainsaw.GimmickContext";
        const DROP: &str = "chainsaw.DropItemContext";
        const CORE: &str = "chainsaw.GimmickCore";
        let named = |n: &str| format!("chainsaw.{n}");
        let kind = |door, trap| Kind {
            door,
            trap,
            how: Way::Flag,
        };
        let once = ONCE.iter().map(|(n, how)| {
            let kind = Kind {
                door: is_door(n),
                trap: None,
                how: how.find(types, &named(n)),
            };
            (named(n), kind)
        });
        let holders = HOLDERS.iter().map(|n| (named(n), kind(false, None)));
        let traps = (TRAPS.iter()).map(|(n, trap)| (named(n), kind(false, Some(*trap))));
        const MINE: &str = "chainsaw.GmSensorBomb";
        const BEAR: &str = "chainsaw.GmLegHoldTrap";
        const DRUM: &str = "chainsaw.GmOilDrum";
        const BAR: &str = "chainsaw.GmDoorLockBase";
        let sleeps = types.slot(BAR, "get_IsSleep");
        let far = [("GmContextDoor", true), ("GimmickContext", false)];
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        unsafe {
            Ok(Self {
                code: function(types, "chainsaw.ContextID", "get_Code", &[])?,
                find: function(
                    types,
                    "chainsaw.ContextID",
                    "findContext",
                    &["System.UInt32"],
                )?,
                gimmicks: function(types, "chainsaw.GimmickManager", "get_Instance", &[])?,
                moving: Slot::of(types, "chainsaw.GimmickManager", "_MoveArray")?,
                core_id: function(types, CORE, "get_ID", &[])?,
                core_context: function(types, CORE, "get_GmkContext", &[])?,
                parts: Slot::of(types, CORE, "_GimmickMove")?,
                flag: function(types, BASE, "getGmFlag", &[])?,
                set_flag: function(types, BASE, "setGmFlag", &[])?,
                about: function(types, BASE, "get_Context", &[])?,
                set_note: function(types, FAR, "pushAttr", &["System.Int32", "System.Byte"])?,
                is_set: function(types, BASE, "get_HasInitialized", &[])?,
                far_flag: function(types, FAR, "getGmFlag", &[])?,
                doors: Kinds::of(
                    types,
                    [
                        (DOOR.to_string(), Leaf::Common),
                        (super::gates::NAME.to_string(), Leaf::Gate),
                    ],
                )?,
                gates: super::gates::Calls::find(types)?,
                boats: Kinds::of(
                    types,
                    ["chainsaw.GmBoat", "chainsaw.GmRailCar", "chainsaw.GmJetSki"]
                        .map(|n| (n.to_string(), ())),
                )?,
                seats: super::seats::Calls::find(types),
                lifts: super::lifts::Calls::find(types),
                lairs: lairs::Calls::find(types)
                    .inspect_err(|e| super::tell(&format!("inimigos à espera: {e}"))),
                ladders: super::ladders::Calls::find(types),
                beasts: {
                    let one = |n: &&str| Ok((named(n), Beast::find(types, &named(n))?));
                    let all: Result<Vec<_>, String> = HERDS.iter().map(one).collect();
                    let all = all.and_then(|all| Kinds::of(types, all));
                    all.inspect_err(|e| super::tell(&format!("os bichos: {e}")))
                        .ok()
                },
                shared: Kinds::of(types, once.chain(holders).chain(traps))?,
                mine: function(types, MINE, "get_Routine", &[])?,
                set_mine: function(types, MINE, "set_Routine", &[])?,
                drum: function(types, DRUM, "get_Routine", &[])?,
                set_drum: function(types, DRUM, "set_Routine", &[])?,
                bear: function(types, BEAR, "get_Routine", &[])?,
                close_bear: function(types, BEAR, "requestSetClosed", &[])?,
                everything: Slot::of(types, "chainsaw.GimmickManager", "_Context")?,
                value: function(types, DOOR, "get_OpenValue", &[])?,
                side: function(types, DOOR, "get_OpenSide", &[])?,
                open: function(types, DOOR, "setOpen", &[])?,
                close: function(types, DOOR, "setClose", &[])?,
                locked: function(types, "chainsaw.GmDoorBase", "get_IsLocked", &[])?,
                bar: Slot::of(types, "chainsaw.GmGateBase", "_GateAttach")?,
                bars: Family::of(types, BAR)?,
                bar_sleeps: sleeps.ok_or("não achei a barra das portas")?,
                passing: Slot::of(types, DOOR, "_KeepOpen")?,
                body: function(types, CORE, "get_GameObject", &[])?,
                transform: function(types, "via.GameObject", "get_Transform", &[])?,
                place: function(types, "via.Transform", "get_Position", &[])?,
                contexts: Kinds::of(types, far.map(|(n, door)| (named(n), door)))?,
                set_far_flag: function(types, FAR, "setGmFlag", &[])?,
                rules: Rules::find(types)?,
                words: Words::find(types)?,
                play: function(
                    types,
                    "chainsaw.PortrayalSettings",
                    "call",
                    &[
                        "System.String",
                        "chainsaw.InteractTrigger",
                        "chainsaw.InteractActionArgs",
                    ],
                )?,
                others_door: Family::of(types, "chainsaw.GmNpcMotionDoor")?,
                items: function(types, "chainsaw.DropItemManager", "get_Instance", &[])?,
                all_items: Slot::of(types, "chainsaw.DropItemManager", "_DropItemContext")?,
                item: function(types, DROP, "getItemID", &[])?,
                count: function(types, DROP, "getCount", &[])?,
                deleted: function(types, DROP, "isDeleted", &[])?,
                delete: function(types, DROP, "delete", &[])?,
                item_contexts: Family::of(types, DROP)?,
                is_key: function(types, "chainsaw.ItemIDDefine", "isKeyItem", &[])?,
                make: function(types, DROP, "generateItemData", &[])?,
                head: function(types, "chainsaw.CharacterContext", "get_HeadUpdater", &[])?,
                keys: function(
                    types,
                    "chainsaw.PlayerHeadUpdater",
                    "get_KeyItemInventoryController",
                    &[],
                )?,
                pick_up: function(
                    types,
                    "chainsaw.KeyItemInventoryController",
                    "pickupItem",
                    &["chainsaw.Item"],
                )?,
            })
        }
    }

    fn code_of(&self, c: Object, id: Object) -> Option<u32> {
        Some((self.code)(c, some(id)?) as u32).filter(|n| *n != 0)
    }

    /// Os endereços de tudo o que se mexe no cenário carregado.
    fn cores(&self, c: Object) -> Vec<usize> {
        let all = some((self.gimmicks)(c)).and_then(|g| self.moving.get(g));
        let all = all.map(array).unwrap_or_default();
        let all = all.into_iter().filter_map(some);
        all.map(|core| core.expose_provenance()).collect()
    }

    /// O que é esta peça, e se está feita. `None`: ainda está nascendo.
    fn piece(&self, c: Object, core: Object) -> Option<Piece> {
        let mut piece = Piece {
            code: self.code_of(c, (self.core_id)(c, core))?,
            shared: false,
            near: None,
            door: None,
            boat: None,
            seat: None,
            lift: None,
            lair: None,
            ladder: None,
            early: false,
            beast: None,
        };
        some((self.core_context)(c, core))?;
        for part in array(self.parts.get(core)?).into_iter().filter_map(some) {
            let shared = self.shared.find(part).filter(|_| piece.near.is_none());
            let (door, boat) = (self.doors.find(part), self.boats.find(part));
            let lair = self.lairs.as_ref().is_ok_and(|l| l.is_one(part));
            piece.shared |= shared.is_some();
            let seat = self.seats.as_ref().is_ok_and(|s| s.is_one(part));
            let beast = self.beasts.as_ref().and_then(|b| b.find(part));
            let ladder = self.ladders.as_ref().is_ok_and(|l| l.is_one(part));
            let none = shared.is_none() && door.is_none() && boat.is_none();
            let lift = self.lifts.as_ref().is_ok_and(|l| l.is_one(part));
            let none = none && !lair && !seat && !ladder && !lift;
            if none || !(self.is_set)(c, part) {
                piece.early |= lair;
                continue;
            }
            piece.beast = piece.beast.or(beast.map(|beast| (part, beast)));
            if let Some(Kind { door, trap, how }) = shared {
                let how = match how {
                    Way::Act { .. } if self.others_door.has(part) => Way::Flag,
                    how => how,
                };
                piece.near = Some(Near {
                    code: piece.code,
                    part,
                    done: self.is_made(c, part, trap, how),
                    door,
                    trap,
                    how,
                });
            }
            piece.door = piece.door.or(door.map(|leaf| (part, leaf)));
            piece.boat = piece.boat.or(boat.map(|()| part));
            piece.seat = piece.seat.or(seat.then_some(part));
            piece.lift = piece.lift.or(lift.then_some(part));
            piece.lair = piece.lair.or(lair.then_some(part));
            piece.ladder = piece.ladder.or(ladder.then_some(part));
        }
        Some(piece)
    }

    /// `part` ainda é uma parte desta peça, e pronta para uso? O que se leu dela é de alguns quadros atrás.
    fn is_still(&self, c: Object, core: Object, code: u32, part: Object) -> bool {
        self.code_of(c, (self.core_id)(c, core)) == Some(code)
            && some((self.core_context)(c, core)).is_some()
            && (self.parts.get(core)).is_some_and(|all| array(all).contains(&part))
            && (self.is_set)(c, part)
    }

    /// O `via.Transform` da peça.
    fn spot(&self, c: Object, core: Object) -> Option<Object> {
        some((self.transform)(c, some((self.body)(c, core))?))
    }

    /// Onde a peça está.
    fn stands(&self, c: Object, core: Object) -> Option<[f32; 3]> {
        let mut at = Four([0.0; 4]);
        (self.place)(&mut at, c, self.spot(c, core)?);
        let [x, y, z, _] = at.0;
        Some([x, y, z])
    }

    /// Ninguém daqui abriria esta porta agora: falta a chave, a história não chegou lá, ou ela está presa pelo outro lado.
    fn is_locked(&self, c: Object, door: Object, leaf: Leaf) -> bool {
        let locked = match leaf {
            Leaf::Common => (self.locked)(c, door),
            Leaf::Gate => self.gates.is_locked(c, door),
        };
        if locked {
            return true;
        }
        let Some(bar) = self.bar.get(door).filter(|b| self.bars.has(*b)) else {
            return false;
        };
        let sleeps = virtuals::entry(bar, self.bar_sleeps).is_some_and(|(_, at)| {
            // SAFETY: é a função que o banco diz ter este número, na classe de que todas estas descendem.
            let sleeps = unsafe { std::mem::transmute::<usize, Is>(at as usize) };
            sleeps(c, bar)
        });
        !sleeps && !(self.flag)(c, bar)
    }

    /// Quanto está aberta, de 0 a 100.
    fn open_by(&self, c: Object, door: Object, leaf: Leaf) -> f32 {
        match leaf {
            Leaf::Common => (self.value)(c, door),
            Leaf::Gate => self.gates.value(c, door),
        }
    }

    /// Por mais um instante a porta não se fecha: o mesmo que o jogo faz enquanto alguém passa. Mandar abrir de novo a cada vez não serve: ela
    /// se fecharia no meio e ficaria batendo.
    fn hold(&self, door: Object, leaf: Leaf) {
        if leaf == Leaf::Gate {
            return self.gates.hold(door);
        }
        if let Some(at) = self.passing.at(door) {
            // SAFETY: um sim ou não de um objeto vivo do jogo, na etapa em que ele deixa mexer no cenário.
            unsafe { std::ptr::with_exposed_provenance_mut::<u8>(at as usize).write(1) };
        }
    }

    /// O contexto de algo que se faz uma vez. As portas comuns não contam.
    fn is_once(&self, at: Object) -> bool {
        self.contexts.find(at) == Some(false)
    }

    /// A parte `turn` de `turns` das coisas do mapa, carregadas ou não. São milhares, e perguntar por todas num quadro só o atrasava.
    fn anywhere(&self, c: Object, turn: usize, turns: usize) -> Vec<(u32, Object)> {
        let all = some((self.gimmicks)(c)).and_then(|g| self.everything.get(g));
        all.map(|all| by_number_part(all, turn, turns))
            .unwrap_or_default()
    }

    /// Está feito, em qualquer lugar do mapa?
    fn is_done(&self, c: Object, code: u32, at: Object) -> bool {
        is_from_elsewhere(code) && self.is_once(at) && (self.far_flag)(c, at)
    }

    /// As regras das trancas, desta parte do mapa inteiro.
    fn some_rules(&self, c: Object, turn: usize, turns: usize) -> Vec<Rule> {
        let all = self.anywhere(c, turn, turns).into_iter();
        all.flat_map(|(_, at)| self.rules.of(c, at, |id| self.code_of(c, id)))
            .collect()
    }

    /// Liga a marca de que uma tranca depende. Carregada, pela peça, que muda à vista; longe, no que o jogo guarda, para a porta que a olha
    /// se abrir também a quem está do outro lado do mapa.
    fn unlock(&self, c: Object, core: Option<Object>, code: u32) -> bool {
        let here = core.and_then(|core| {
            let part = array(self.parts.get(core)?).into_iter().find_map(some)?;
            self.is_still(c, core, code, part).then_some(part)
        });
        if let Some(part) = here {
            let nothing = std::ptr::null_mut();
            (self.set_flag)(c, part, true, nothing, nothing);
            return (self.flag)(c, part);
        }
        let all = some((self.gimmicks)(c)).and_then(|g| self.everything.get(g));
        let mut all = all.map(by_number).unwrap_or_default().into_iter();
        let Some((_, at)) = all.find(|(id, _)| *id == code) else {
            return false;
        };
        (self.set_far_flag)(c, at, true);
        (self.far_flag)(c, at)
    }

    /// A parte `turn` de `turns` dos itens da partida.
    fn some_items(&self, c: Object, turn: usize, turns: usize) -> Vec<(u32, Object)> {
        let all = some((self.items)(c)).and_then(|i| self.all_items.get(i));
        all.map(|all| by_number_part(all, turn, turns))
            .unwrap_or_default()
    }
}

/// Como ler as regras das trancas (`RuleStratum`): cada uma tem condições, e só interessam as que olham a marca de outra peça. As que olham a
/// história já passam com ela.
struct Rules {
    contexts: Family,
    /// O número de `getLockParam` na tabela da classe: cada tipo de passagem guarda as regras num lugar.
    of: i16,
    when: Slot,
    locks: Slot,
    looks: Slot,
    look: Slot,
    marks: Family,
    mark: Slot,
    on: Slot,
}

impl Rules {
    fn find(types: &Db) -> Result<Self, String> {
        const CONTEXT: &str = "chainsaw.GmContextLockParam";
        let rule = |n: &str| format!("chainsaw.RuleStratum.{n}");
        let look = rule("ParticleGmFlag");
        Ok(Self {
            contexts: Family::of(types, CONTEXT)?,
            of: (types.slot(CONTEXT, "getLockParam")).ok_or("não achei as regras das trancas")?,
            when: Slot::of(types, &rule("Stratum"), "_Enable")?,
            locks: Slot::of(types, &rule("StratumBool"), "Value")?,
            looks: Slot::of(types, &rule("Rule"), "Matters")?,
            look: Slot::of(types, &rule("Container"), "_Data")?,
            marks: Family::of(types, &look)?,
            mark: Slot::of(types, &look, "ID")?,
            on: Slot::of(types, &look, "CompareValue")?,
        })
    }

    fn of(&self, c: Object, at: Object, code: impl Fn(Object) -> Option<u32>) -> Vec<Rule> {
        let all = Some(at).filter(|at| self.contexts.has(*at)).and_then(|at| {
            let (_, of) = virtuals::entry(at, self.of)?;
            // SAFETY: é a função que o banco diz ter este número, na classe de que todas estas descendem.
            let of = unsafe { std::mem::transmute::<usize, Get>(of as usize) };
            some(of(c, at))
        });
        let yes = |slot: &Slot, of| {
            let mut one = [0u8];
            (slot.at(of)).is_some_and(|at| ProcessMemory.read(at, &mut one) && one[0] != 0)
        };
        let look = |container: Object| {
            let look = self.look.get(container).filter(|l| self.marks.has(*l))?;
            Some((code(self.mark.get(look)?)?, yes(&self.on, look)))
        };
        let rule = |one: Object| {
            let looks = array(self.looks.get(self.when.get(one)?)?);
            Some(Rule {
                locks: yes(&self.locks, one),
                looks: (looks.into_iter().filter_map(some).filter_map(look)).collect(),
            })
        };
        let all = all.map(array).unwrap_or_default();
        all.into_iter().filter_map(some).filter_map(rule).collect()
    }
}

/// As portas que se abrem e se fecham sozinhas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Leaf {
    Common,
    /// O portão grande ([`super::gates`]).
    Gate,
}

/// Uma peça do cenário carregado, como estava na última leitura dela.
struct Piece {
    code: u32,
    /// Alguma parte dela é das que se dividem, pronta ou não.
    shared: bool,
    near: Option<Near>,
    door: Option<(Object, Leaf)>,
    boat: Option<Object>,
    seat: Option<Object>,
    lift: Option<Object>,
    lair: Option<Object>,
    ladder: Option<Object>,
    /// Guarda um inimigo, e ainda não está pronta: não se sabe qual.
    early: bool,
    beast: Option<(Object, Beast)>,
}

// SAFETY: são só endereços; quem os usa é a etapa do jogo, que confere antes se ainda são desta peça (`Calls::is_still`).
unsafe impl Send for Piece {}

/// O que se divide numa peça.
#[derive(Clone, Copy)]
struct Near {
    code: u32,
    part: Object,
    done: bool,
    /// Uma passagem. O resto (caixas, alavancas, quebra-cabeças) acontece sem aviso.
    door: bool,
    trap: Option<Trap>,
    how: Way,
}

/// O que a sala já sabe do mundo.
#[derive(Default)]
pub struct Things {
    done: HashSet<u32>,
    /// Feito no jogo de um amigo, e aqui o lugar ainda não carregou.
    owed: HashSet<u32>,
    /// Destas, as que não mudam à vista: esperam a peça sair de cena, e o jogo a carrega já feita.
    later: HashSet<u32>,
    /// As estantes empurradas por um amigo que ainda andam aqui.
    shoved: HashMap<u32, Instant>,
    /// O que já foi para o registro, para ir uma vez só.
    told: HashSet<u32>,
    /// O que dizer do que se faz: as portas e os itens-chave.
    acts: HashMap<u32, (Act, String)>,
    /// Que itens são chaves, já perguntado.
    keys: HashMap<i32, bool>,
    doors: Doors,
    /// O que as trancas do mapa olham.
    locks: Locks,
    /// Portas que um amigo segura abertas.
    held: HashSet<u32>,
    gates: Stays,
    begun: Option<Instant>,
    looked: Option<Instant>,
    /// O que está longe já foi lido inteiro uma vez, e em que parte vai a leitura de agora.
    whole: bool,
    turn: usize,
    /// A sala já perguntou: a primeira leitura anda a cada quadro. Em que pedaço ela está, e as regras das trancas lidas até ali.
    asked: bool,
    first: usize,
    rules: Vec<Rule>,
    /// As peças do cenário carregado.
    loaded: Roster<Piece>,
    /// Os itens-chave da partida: qual é, e se já foi pego.
    prizes: HashMap<u32, (i32, bool)>,
    item_turn: usize,
    herd: Herd,
    /// Os bichos já vistos de perto em que a marca não diz se morreram.
    fickle: HashSet<u32>,
}

/// Em quantos pedaços se leem as coisas do mapa inteiro e os itens. Num quadro vão tantos quantos couberem no tempo.
const TURNS: usize = 64;
/// O que cada quadro gasta com as peças carregadas, com o mapa inteiro e com os itens. De uma vez eram 3 a 6 ms na vila.
const FOR_PIECES: Duration = Duration::from_micros(150);
const FOR_THE_MAP: Duration = Duration::from_micros(120);
const FOR_ITEMS: Duration = Duration::from_micros(50);
/// E com a primeira leitura, ao entrar na sala: de uma vez eram 22 ms.
const FOR_THE_START: Duration = Duration::from_micros(350);

const LOOK: Duration = Duration::from_millis(100);
/// O quanto está aberta vai de 0 a 100.
const SHUT: f32 = 5.0;

impl Things {
    /// Outra partida, ou o fim da sala.
    pub fn forget(&mut self) {
        (self.done, self.owed, self.told) = Default::default();
        self.later.clear();
        _ = self.doors.end();
        self.gates = Stays::default();
        (self.whole, self.turn) = Default::default();
        self.locks = Locks::default();
        self.loaded = Roster::default();
        self.prizes.clear();
        self.item_turn = 0;
        (self.asked, self.first) = Default::default();
        self.rules.clear();
    }

    /// Um pedaço da primeira leitura: as trancas, o mapa com os itens, e o que está carregado. Verdadeiro = já se sabe tudo.
    pub fn begin(&mut self, c: Object, calls: &Calls) -> bool {
        self.asked = true;
        let mut late = spent(FOR_THE_START);
        while !self.whole {
            match self.first {
                turn @ 0..TURNS => {
                    self.rules.extend(calls.some_rules(c, turn, TURNS));
                    self.first += 1;
                    if self.first == TURNS {
                        self.know_locks();
                    }
                }
                turn if turn < 2 * TURNS => {
                    self.read_part(c, calls, turn - TURNS, TURNS);
                    self.read_items(c, calls, turn - TURNS, TURNS);
                    self.first += 1;
                }
                _ => {
                    self.meet(c, calls);
                    self.read_pieces(c, calls, FOR_PIECES);
                    self.whole = self.loaded.is_whole();
                    if self.whole {
                        super::tell(&format!(
                            "{} coisas já feitas nesta partida",
                            self.done.len()
                        ));
                    }
                }
            }
            if late() {
                break;
            }
        }
        self.whole
    }

    fn know_locks(&mut self) {
        let found = locks::find(&std::mem::take(&mut self.rules));
        self.locks = Locks::new(&found.opens);
        super::tell(&format!(
            "{} marcas destrancam portas, e {} também trancam: {:?}",
            found.opens.len(),
            found.shuts.len(),
            found.shuts,
        ));
    }

    /// Quem está no cenário agora: antes de usar qualquer peça de `loaded`, em cada quadro.
    fn meet(&mut self, c: Object, calls: &Calls) {
        self.loaded.meet(calls.cores(c));
    }

    fn read_pieces(&mut self, c: Object, calls: &Calls, limit: Duration) {
        let one = |core| calls.piece(c, std::ptr::with_exposed_provenance_mut(core));
        self.loaded.read(one, spent(limit));
    }

    fn read_items(&mut self, c: Object, calls: &Calls, turn: usize, turns: usize) {
        for (code, item) in calls.some_items(c, turn, turns) {
            let kind = (calls.item)(c, item);
            let key = self.keys.entry(kind);
            if *key.or_insert_with(|| (calls.is_key)(c, kind)) {
                let gone = (calls.deleted)(c, item) || (calls.count)(c, item) <= 0;
                self.prizes.insert(code, (kind, gone));
            }
        }
    }

    /// As peças que se dividem, com a peça de que cada uma é parte.
    fn near(&self) -> Vec<(Object, Near)> {
        let one = |(core, p): (usize, &Piece)| {
            Some((std::ptr::with_exposed_provenance_mut(core), p.near?))
        };
        self.loaded.iter().filter_map(one).collect()
    }

    /// Os barcos carregados: o número, a peça e o `via.Transform` dela.
    pub(super) fn boats(&mut self, c: Object, calls: &Calls) -> Vec<(u32, Object, Object)> {
        self.meet(c, calls);
        let one = |(core, p): (usize, &Piece)| {
            let (core, boat) = (std::ptr::with_exposed_provenance_mut(core), p.boat?);
            (calls.is_still(c, core, p.code, boat)).then_some(())?;
            Some((p.code, boat, calls.spot(c, core)?))
        };
        self.loaded.iter().filter_map(one).collect()
    }

    /// As peças carregadas que só um usa de cada vez.
    pub(super) fn seats(&mut self, c: Object, calls: &Calls) -> Vec<(u32, Object)> {
        self.meet(c, calls);
        let one = |(core, p): (usize, &Piece)| {
            let (core, seat) = (std::ptr::with_exposed_provenance_mut(core), p.seat?);
            (calls.is_still(c, core, p.code, seat)).then_some((p.code, seat))
        };
        self.loaded.iter().filter_map(one).collect()
    }

    /// O que vai e volta, carregado agora.
    pub(super) fn lifts(&mut self, c: Object, calls: &Calls) -> Vec<(u32, Object)> {
        self.meet(c, calls);
        let one = |(core, p): (usize, &Piece)| {
            let (core, lift) = (std::ptr::with_exposed_provenance_mut(core), p.lift?);
            (calls.is_still(c, core, p.code, lift)).then_some((p.code, lift))
        };
        self.loaded.iter().filter_map(one).collect()
    }

    /// As escadas carregadas, e onde está cada uma.
    pub(super) fn ladders(&mut self, c: Object, calls: &Calls) -> Vec<(u32, Object, [f32; 3])> {
        self.meet(c, calls);
        let one = |(core, p): (usize, &Piece)| {
            let (core, part) = (std::ptr::with_exposed_provenance_mut(core), p.ladder?);
            (calls.is_still(c, core, p.code, part)).then_some(())?;
            Some((p.code, part, calls.stands(c, core)?))
        };
        self.loaded.iter().filter_map(one).collect()
    }

    /// Os inimigos que uma peça daqui ainda segura, com a peça.
    pub(super) fn waiting(&mut self, c: Object, calls: &Calls) -> Vec<(u32, Object)> {
        let Ok(lairs) = &calls.lairs else {
            return Vec::new();
        };
        self.meet(c, calls);
        let one = |(core, p): (usize, &Piece)| {
            let (core, part) = (std::ptr::with_exposed_provenance_mut(core), p.lair?);
            (calls.is_still(c, core, p.code, part)).then_some(())?;
            Some((calls.code_of(c, lairs.waiting(part)?)?, part))
        };
        self.loaded.iter().filter_map(one).collect()
    }

    /// Falta ler alguma peça que chegou agora: um inimigo novo pode ser de uma delas.
    pub(super) fn is_unsure(&self) -> bool {
        self.whole && !(self.loaded.is_whole() && self.loaded.iter().all(|(_, p)| !p.early))
    }

    /// Os bichos carregados: os que um amigo assustou fogem dele aqui também.
    pub(super) fn scare(&mut self, c: Object, calls: &Calls, told: &[(u32, [f32; 3])]) {
        self.meet(c, calls);
        let one = |(core, p): (usize, &Piece)| {
            let (part, beast) = p.beast?;
            let core = std::ptr::with_exposed_provenance_mut(core);
            (calls.is_still(c, core, p.code, part)).then_some((p.code, part, beast))
        };
        let all: Vec<_> = self.loaded.iter().filter_map(one).collect();
        let seen: Vec<_> = (all.iter())
            .map(|(code, part, beast)| (*code, (beast.step)(c, *part) == beast.runs))
            .collect();
        let ids: Vec<_> = told.iter().map(|(id, _)| *id).collect();
        for id in self.herd.step(&seen, &ids, Instant::now()) {
            let from = told.iter().find(|(n, _)| *n == id).map(|(_, at)| *at);
            let who = all.iter().find(|(code, ..)| *code == id);
            if let (Some([x, y, z]), Some((_, part, beast))) = (from, who) {
                (beast.flee)(c, *part, &Four([x, y, z, 0.0]));
            }
        }
    }

    /// Os que fogem da pessoa daqui, para os amigos.
    pub(super) fn scares_text(&self) -> Option<String> {
        self.herd.text(Instant::now())
    }

    /// Solta um deles, como se a pessoa daqui tivesse chegado à peça.
    pub(super) fn release(&mut self, c: Object, calls: &Calls, who: u32) -> bool {
        let all = self.waiting(c, calls);
        let Some((_, part)) = all.iter().find(|(id, _)| *id == who) else {
            return false;
        };
        (calls.lairs.as_ref()).is_ok_and(|lairs| lairs.release(c, *part))
    }

    /// As portas comuns carregadas, com o número e onde estão.
    fn doors(&self, c: Object, calls: &Calls) -> Vec<(u32, (Object, Leaf), [f32; 3])> {
        let one = |(core, p): (usize, &Piece)| {
            let (core, door) = (std::ptr::with_exposed_provenance_mut(core), p.door?);
            (calls.is_still(c, core, p.code, door.0)).then_some(())?;
            Some((p.code, door, calls.stands(c, core)?))
        };
        self.loaded.iter().filter_map(one).collect()
    }

    /// A peça carregada deste número. `Err`: ainda não se sabe, faltam peças por ler.
    fn core(&self, code: u32) -> Result<Option<Object>, ()> {
        let mut all = self.loaded.iter();
        match all.find(|(_, p)| p.code == code) {
            Some((core, _)) => Ok(Some(std::ptr::with_exposed_provenance_mut(core))),
            None if self.loaded.is_whole() => Ok(None),
            None => Err(()),
        }
    }

    /// Um quadro de jogo: um pedaço do que está longe, e dos itens.
    fn read_far(&mut self, c: Object, calls: &Calls) {
        if !self.whole {
            if self.asked {
                self.begin(c, calls);
            }
            return;
        }
        let fickle = |(_, p): (usize, &Piece)| {
            let near = p.near.filter(|n| matches!(n.how, Way::Dies { .. }))?;
            Some(near.code)
        };
        self.fickle.extend(self.loaded.iter().filter_map(fickle));
        let mut late = spent(FOR_THE_MAP);
        for _ in 0..TURNS {
            self.read_part(c, calls, self.turn, TURNS);
            self.turn = (self.turn + 1) % TURNS;
            if late() {
                break;
            }
        }
        let mut late = spent(FOR_ITEMS);
        for _ in 0..TURNS {
            self.read_items(c, calls, self.item_turn, TURNS);
            self.item_turn = (self.item_turn + 1) % TURNS;
            if late() {
                break;
            }
        }
    }

    fn read_part(&mut self, c: Object, calls: &Calls, turn: usize, turns: usize) {
        for (code, at) in calls.anywhere(c, turn, turns) {
            if !self.fickle.contains(&code) && calls.is_done(c, code, at) {
                self.done.insert(code);
            }
            if self.locks.has(code) {
                self.locks.read(code, (calls.far_flag)(c, at));
            }
        }
    }

    /// Falta a primeira leitura: enquanto o lugar carrega, o que o jogo diz ainda não é o que o save tem.
    pub fn is_new(&self) -> bool {
        !self.whole
    }

    /// O que há e se está feito, depois de [`Self::begin`]. Aproveita e faz aqui o que falta e já carregou.
    ///
    /// O que está longe entra calado: já estava feito antes da sala, ou foi um amigo que contou.
    pub fn marks(
        &mut self,
        c: Object,
        calls: &Calls,
        mut name: impl FnMut(i32) -> String,
    ) -> Vec<Mark> {
        let mut found: HashMap<u32, (String, bool)> = HashMap::new();
        self.meet(c, calls);
        // O que um amigo fez e não se divide.
        let told = &mut self.told;
        for (_, Piece { code, shared, .. }) in self.loaded.iter() {
            let alone = !shared && self.owed.contains(code) && !self.locks.has(*code);
            if alone && told.insert(*code) {
                super::tell(&format!("{code}: um amigo fez, e cada um faz o seu"));
            }
        }
        for (core, near) in self.near() {
            let code = near.code;
            // Vista por fazer há alguns quadros: antes de mexer nela, pergunta de novo.
            let undone = || {
                calls.is_still(c, core, code, near.part)
                    && !calls.is_made(c, near.part, near.trap, near.how)
            };
            if near.done {
                self.owed.remove(&code);
                self.done.insert(code);
            } else if self.owed.contains(&code) {
                if undone() {
                    self.finish(c, calls, &near);
                }
                if self.told.insert(code) {
                    super::tell(&format!("um amigo já fez {code}: feito aqui também"));
                }
            } else if matches!(near.how, Way::Act { .. }) && self.done.contains(&code) && undone() {
                // Uma porta que se abriu e saiu de cena volta fechada: o jogo só guarda a marca de quem passou por ela.
                self.finish(c, calls, &near);
            }
            let name = if near.door { "porta" } else { "" };
            if near.door {
                self.acts.insert(code, (Act::Door, String::new()));
            }
            found.insert(code, (name.into(), self.is_done(code)));
        }
        for code in self.done.iter().chain(&self.owed) {
            let far = || (String::new(), true);
            found.entry(*code).or_insert_with(far);
        }
        // As desligadas também: só assim a chave usada agora, aqui, é novidade para os amigos.
        for (code, on) in self.locks.all() {
            let known = found.entry(code).or_insert((String::new(), false));
            known.1 |= on || self.done.contains(&code) || self.owed.contains(&code);
        }
        for (code, (kind, gone)) in &self.prizes {
            let name = name(*kind);
            self.acts.insert(*code, (Act::Key, name.clone()));
            found.insert(*code, (name, *gone));
        }
        let mark = |(id, (name, on))| Mark {
            id,
            milestone: false,
            name,
            on,
        };
        found.into_iter().map(mark).collect()
    }

    /// O que se fez nesta marca. `None` = nada que valha um aviso.
    pub fn act(&self, code: u32) -> Option<(Act, String)> {
        self.acts.get(&code).cloned()
    }

    fn is_done(&self, code: u32) -> bool {
        self.done.contains(&code) || self.owed.contains(&code)
    }

    /// Um amigo já fez isto, e aqui só acontece quando a área dele carregar.
    pub fn waits(&self, code: u32) -> bool {
        self.owed.contains(&code)
    }

    /// Um amigo fez isto no jogo dele. Falso = aqui não há como.
    pub fn raise(&mut self, c: Object, calls: &Calls, me: Object, id: u32) -> bool {
        match id >> 29 {
            GIMMICK | DYNAMIC => {
                self.locks.ask(id);
                if !self.done.contains(&id) {
                    // Não se sabe daqui que peça é: só quando ela carregar, e se for das que se dividem, é que muda.
                    self.owed.insert(id);
                }
                true
            }
            ITEM => calls.hand_over(c, me, id).is_some(),
            _ => false,
        }
    }

    /// Faz agora o que já dá: quem está perto vê na hora.
    pub fn settle(&mut self, c: Object, calls: &Calls) {
        if self.owed.is_empty() {
            return;
        }
        self.meet(c, calls);
        for (core, near) in self.near() {
            let owed = !near.done && self.owed.contains(&near.code);
            if owed && calls.is_still(c, core, near.code, near.part) {
                self.finish(c, calls, &near);
                // Já valeu aqui: não é algo que espera a pessoa chegar.
                if calls.is_made(c, near.part, near.trap, near.how) {
                    self.owed.remove(&near.code);
                    self.done.insert(near.code);
                }
            }
        }
    }

    fn finish(&mut self, c: Object, calls: &Calls, near: &Near) {
        if let Way::Later = near.how {
            if self.later.insert(near.code) {
                super::tell(&format!(
                    "{}: um amigo fez, e aqui só muda quando o jogo a carregar de novo",
                    near.code
                ));
            }
        } else {
            if let Way::Shove { .. } = near.how {
                self.shoved.insert(near.code, Instant::now());
            }
            calls.finish(c, near, self.gates.side(near.code));
        }
    }

    /// As estantes empurradas que já chegaram ao lugar.
    fn settle_shelves(&mut self, c: Object, calls: &Calls) {
        if self.shoved.values().all(|at| at.elapsed() < SHOVED) {
            return;
        }
        for (core, near) in self.near() {
            let ready = (self.shoved.get(&near.code)).is_some_and(|at| at.elapsed() >= SHOVED);
            if let Way::Shove { set, step, .. } = near.how
                && ready
                && calls.is_still(c, core, near.code, near.part)
            {
                set(c, near.part, step);
            }
        }
        self.shoved.retain(|_, at| at.elapsed() < SHOVED);
    }

    /// As que não mudam à vista e já saíram de cena: a marca faz o jogo carregá-las feitas.
    fn finish_later(&mut self, c: Object, calls: &Calls) {
        if self.later.is_empty() {
            return;
        }
        let is_gone = |code: &u32| self.core(*code) == Ok(None);
        let (gone, here): (HashSet<u32>, _) = self.later.iter().copied().partition(is_gone);
        self.later = here;
        for code in gone {
            calls.unlock(c, None, code);
        }
    }

    /// As portas que se abriram neste jogo, para os amigos.
    pub fn doors_text(&self) -> Option<String> {
        self.doors.text()
    }

    /// Um quadro das portas. `me` = quem joga aqui, se estiver de pé; `told` = o que os amigos dizem das deles. Aproveita e lê um pedaço do que
    /// está longe.
    pub fn step(&mut self, c: Object, calls: &Calls, me: Option<[f32; 3]>, told: &[Told]) {
        self.read_far(c, calls);
        crate::coop::laps::lap("peças: o mapa");
        self.meet(c, calls);
        if self.whole {
            self.read_pieces(c, calls, FOR_PIECES);
        }
        crate::coop::laps::lap("peças: as carregadas");
        let now = Instant::now();
        if self.looked.is_some_and(|at| now - at < LOOK) {
            return;
        }
        self.looked = Some(now);
        let begun = *self.begun.get_or_insert(now);
        let ms = (now - begun).as_millis() as i64;
        for id in self.locks.owed().collect::<Vec<_>>() {
            let Ok(core) = self.core(id) else { continue };
            let on = calls.unlock(c, core, id);
            self.locks.read(id, on);
            if self.told.insert(id) {
                super::tell(&format!("tranca: um amigo ligou {id}; aqui: {on}"));
            }
        }
        self.finish_later(c, calls);
        self.settle_shelves(c, calls);
        self.gates.hear(told);
        let all = self.doors(c, calls);
        for (id, (door, leaf), at) in &all {
            if self.held.contains(id) || (*leaf == Leaf::Gate && self.gates.holds(*id)) {
                calls.hold(*door, *leaf);
            }
            let seen = Seen {
                door: *id,
                value: calls.open_by(c, *door, *leaf),
                shut: SHUT,
                side: match leaf {
                    Leaf::Common => (calls.side)(c, *door),
                    Leaf::Gate => calls.gates.side(*door),
                },
                near: me.is_some_and(|me| is_by(*at, me)),
                locked: calls.is_locked(c, *door, *leaf),
            };
            if seen.locked && told.iter().any(|t| t.door == *id) && self.told.insert(*id) {
                super::tell(&format!(
                    "porta {id}: aberta no jogo de um amigo e trancada aqui: fica como está"
                ));
            }
            let what = match leaf {
                Leaf::Common => self.doors.look(seen, told, ms),
                Leaf::Gate => {
                    // Aberto, os amigos ficam sabendo; e o que eles dizem vale mesmo depois de o deles se fechar.
                    _ = self.doors.look(seen, &[], ms);
                    self.gates.look(seen, ms)
                }
            };
            match what {
                Some(doors::Do::Open(side)) => {
                    match leaf {
                        Leaf::Common => {
                            (calls.open)(c, *door, side.unwrap_or(seen.side), true);
                        }
                        Leaf::Gate => calls.gates.open(c, *door, side.unwrap_or(seen.side)),
                    }
                    self.held.insert(*id);
                    super::tell(&format!("porta {id}: aberta por um amigo, lado {side:?}"));
                }
                Some(what @ (doors::Do::Close | doors::Do::GiveUp)) => {
                    self.held.remove(id);
                    match leaf {
                        Leaf::Common => (calls.close)(c, *door),
                        Leaf::Gate => calls.gates.close(c, *door),
                    }
                    let why = match what {
                        doors::Do::GiveUp => "o jogo daqui a fecha toda vez, e ela fica assim",
                        _ => "fechada por um amigo, ou trancada aqui",
                    };
                    super::tell(&format!("porta {id}: {why}"));
                }
                None => {}
            }
        }
        let here: Vec<_> = all.iter().map(|(id, ..)| *id).collect();
        self.doors.only(&here);
    }

    /// Fim da sala: a porta que um amigo segurava se fecha sozinha, como as outras.
    pub fn let_go(&mut self) {
        self.held.clear();
        self.gates = Stays::default();
    }
}

/// Quem está em `who` está junto desta porta, no mesmo andar?
fn is_by(door: [f32; 3], who: [f32; 3]) -> bool {
    let flat = (who[0] - door[0]).hypot(who[2] - door[2]);
    flat <= NEAR_M && (who[1] - door[1]).abs() <= NEAR_M
}

impl Calls {
    /// Esta peça está feita? A armadilha e a porta que se abre com um movimento dizem pelo passo em que estão: a marca delas vem depois, ou não vem.
    fn is_made(&self, c: Object, part: Object, trap: Option<Trap>, how: Way) -> bool {
        match how {
            Way::Act { step, .. } if step(c, part) != 0 => return true,
            _ => {}
        }
        if let Some(dead) = how.is_dead(c, part) {
            return dead;
        }
        let step = trap.map(|trap| match trap {
            Trap::Mine => trap.is_spent((self.mine)(c, part)),
            Trap::Bear => trap.is_spent((self.bear)(c, part)),
            Trap::Drum => trap.is_spent((self.drum)(c, part)),
        });
        step.unwrap_or_else(|| (self.flag)(c, part))
    }

    /// `side`: para que lado um amigo abriu o portão.
    fn finish(&self, c: Object, near: &Near, side: Option<i32>) {
        // Já foi embora daqui, ou ainda não apareceu: os passos depois do da morte são os de quem está fora de cena.
        if let Way::Dies { step, dead, .. } = near.how
            && step(c, near.part) >= dead
        {
            return;
        }
        // O passo vai antes da marca: a mina que ainda espera e se vê marcada estoura.
        match near.trap {
            Some(Trap::Mine) => (self.set_mine)(c, near.part, MINE_DONE),
            // Com alguém preso nela aqui, ela se fecha sozinha quando ele sair.
            Some(Trap::Bear) if (self.bear)(c, near.part) == 0 => (self.close_bear)(c, near.part),
            Some(Trap::Drum) if (self.drum)(c, near.part) == 0 => {
                (self.set_drum)(c, near.part, DRUM_GONE)
            }
            Some(Trap::Bear | Trap::Drum) | None => {}
        }
        let nothing = std::ptr::null_mut();
        if let Way::Act { run, which, .. } = near.how {
            // Sem a marca: com ela, o jogo recusa abri-la, e a carrega fechada.
            return run(c, near.part, which);
        }
        if let Way::Call(run) = near.how {
            run(c, near.part);
        }
        if let Way::Count { all, tell, id } = near.how
            && let Some((all, id)) = some(all(c)).zip(some(id(c, near.part)))
        {
            tell(c, all, COIN_HIT, id, 0);
        }
        // É a marca que o jogo guarda, e lê quando a peça carrega de novo.
        (self.set_flag)(c, near.part, true, nothing, nothing);
        match near.how {
            Way::Step(set, step) => set(c, near.part, step),
            Way::Dies { set, dead, .. } => set(c, near.part, dead),
            Way::Shown(show, set, step) => {
                show(c, near.part, true);
                set(c, near.part, step);
            }
            Way::Play(port, name) => self.show(c, near.part, port, &[name]),
            Way::Both(port, names) => self.show(c, near.part, port, &names),
            Way::Hold(keep) => keep(c, near.part, true),
            Way::Swing => {
                let side = side.unwrap_or_else(|| self.gates.side(near.part));
                self.gates.open(c, near.part, side);
            }
            // O que `onAcceptExecute` faz, sem a pessoa que empurra.
            Way::Roll {
                play,
                clear,
                by,
                motion,
            } => {
                play(c, near.part, motion);
                let mut way = [0u8; 12];
                if (by.at(near.part)).is_some_and(|at| ProcessMemory.read(at, &mut way)) {
                    let one =
                        |i: usize| f32::from_le_bytes([way[i], way[i + 1], way[i + 2], way[i + 3]]);
                    clear(c, near.part, &Four([one(0), one(4), one(8), 0.0]));
                }
            }
            Way::Topple(run) => {
                run(c, near.part, OPENS);
                run(c, near.part, CLEARS);
            }
            // O passo vem depois, com ela no lugar ([`Things::settle_shelves`]).
            Way::Shove { play, motion, .. } => {
                self.note(c, near.part);
                play(c, near.part, motion);
            }
            Way::Unboard(port) => {
                self.note(c, near.part);
                self.show(c, near.part, port, &["Use", "Open"]);
            }
            Way::Flag | Way::Act { .. } | Way::Call(_) | Way::Count { .. } | Way::Later => {}
        }
    }

    /// Toca estas animações da peça.
    fn show(&self, c: Object, part: Object, port: Slot, names: &[&str]) {
        let nothing = std::ptr::null_mut();
        for name in names {
            let port = port.get(part);
            if let Some((port, name)) = port.zip(self.words.text(c, name)) {
                (self.play)(c, port, name, nothing, nothing);
            }
        }
    }

    /// O atributo 1: a estante foi movida, ou as tábuas saíram.
    fn note(&self, c: Object, part: Object) {
        if let Some(at) = some((self.about)(c, part)) {
            (self.set_note)(c, at, 1, 1);
        }
    }

    /// O item-chave que um amigo pegou: um para a pessoa daqui, e o do chão some.
    fn hand_over(&self, c: Object, me: Object, id: u32) -> Option<()> {
        let at = some((self.find)(c, id)).filter(|at| self.item_contexts.has(*at))?;
        if (self.deleted)(c, at) || (self.count)(c, at) <= 0 {
            return Some(());
        }
        // Só os itens-chave: nunca o saque nem o dinheiro.
        (self.is_key)(c, (self.item)(c, at)).then_some(())?;
        let bag = some((self.keys)(c, some((self.head)(c, me))?))?;
        let item = some((self.make)(c, at))?;
        (self.pick_up)(c, bag, item).then(|| (self.delete)(c, at))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_once(name: &str) -> bool {
        ONCE.iter().any(|(n, _)| *n == name)
    }

    /// Lidas no código de cada uma, e a barreira também no jogo: só com o passo, elas mudam por dentro e continuam de pé.
    #[test]
    fn what_the_blow_swaps_is_not_done_by_the_step_alone() {
        for name in ["GmBlastRock", "GmRailCarBarricade", "GmStrikeRock"] {
            let how = ONCE.iter().find(|(n, _)| *n == name).map(|(_, how)| *how);
            assert!(matches!(how, Some(Shown(_) | Call(_))), "de pé: {name}");
        }
    }

    /// As classes que não ouvem a marca, nem olham para ela a cada quadro: ligada só ela, ficariam com o botão apagado e a passagem fechada.
    #[test]
    fn a_way_is_never_only_marked_when_the_mark_does_not_move_it() {
        const DEAF: &[&str] = &[
            "GmAbyssBlastWall",
            "GmAppearanceDoor",
            "GmAtticAccessDoor",
            "GmBigDoor",
            "GmBlastRock",
            "GmBreakDoor",
            "GmBreakWall",
            "GmCesspoolLid",
            "GmCesspoolStick",
            "GmCh1d3z0Nest",
            "GmDoorPryopen",
            "GmDoubleInteract",
            "GmDrawbridge",
            "GmHitWall",
            "GmAtticLid",
            "GmFallChandelier",
            "GmFallPicture",
            "GmFallTopBoard",
            "GmHoldHandle",
            "GmManualMoveControllerBase",
            "GmPuzzleBooks",
            "GmPuzzleChair2Control",
            "GmPuzzleLantern2",
            "GmTimingShutter",
            "GmWallClock",
            "GmFallenShelf",
            "GmFloorBoard",
            "GmMotionDoor",
            "GmMotionHatch",
            "GmPushMove",
            "GmRailCarBarricade",
            "GmRailSwitch",
            "GmShieldPuzzle",
            "GmShootPicture",
            "GmStrikeRock",
            "GmWindmill",
        ];
        for name in DEAF {
            let how = ONCE.iter().find(|(n, _)| n == name).map(|(_, how)| *how);
            assert!(how.is_some_and(|how| how != Flag), "{name}");
        }
    }

    #[test]
    fn a_door_opened_by_a_move_is_done_by_its_step() {
        extern "system-unwind" fn open(_: Object, _: Object) -> i32 {
            2
        }
        extern "system-unwind" fn run(_: Object, _: Object, _: i32) {}
        let how = Way::Act {
            run,
            step: open,
            which: OPENS,
        };
        let Way::Act { step, .. } = how else { panic!() };
        assert_ne!(step(std::ptr::null_mut(), std::ptr::null_mut()), 0);
        assert!(ONCE.contains(&("GmMotionDoor", Acts(OPENS))));
    }

    #[test]
    fn only_what_is_done_once_waits_for_its_place() {
        // Números lidos no jogo: uma porta da vila, uma tranca do lago.
        assert!(is_from_elsewhere(537_659_132) && is_from_elsewhere(2_850_283_630));
        for other in [ITEM << 29 | 7, 3 << 29 | 7, 7] {
            assert!(!is_from_elsewhere(other));
        }
    }

    #[test]
    fn boxes_open_to_everyone_without_a_word_and_the_storage_stays_alone() {
        assert!(HOLDERS.iter().all(|n| !is_once(n)));
        for own in ["GmItemBox", "GmSaveLoadWoodBox"] {
            assert!(!is_once(own) && !HOLDERS.contains(&own), "{own}");
        }
    }

    #[test]
    fn only_what_opens_a_way_is_told() {
        for door in ["GmDoorPryopen", "GmSimpleGate", "GmSwordShutter"] {
            assert!(is_once(door) && is_door(door), "{door}");
        }
        for other in ["GmLever", "GmChain", "GmPuzzleLantern", "GmWindowBoard"] {
            assert!(is_once(other) && !is_door(other), "{other}");
        }
        assert!(!HOLDERS.iter().any(|n| is_door(n)));
    }

    #[test]
    fn a_floor_that_stays_fallen_falls_for_all_and_a_trap_only_for_who_steps_on_it() {
        assert!(ONCE.contains(&("GmFallingFloorDown", Play("Fall"))));
        for own in ["GmFallingFloorTrap", "GmBreakStage"] {
            assert!(!is_once(own) && !HOLDERS.contains(&own), "{own}");
        }
    }

    #[test]
    fn a_beast_dead_in_one_game_is_dead_in_all_without_a_word() {
        for beast in HERDS.iter().chain(&["GmMouse"]) {
            let how = ONCE.iter().find(|(n, _)| n == beast).map(|(_, how)| *how);
            assert!(matches!(how, Some(Step("Die") | Dies("Die"))) && !is_door(beast));
        }
    }

    extern "system-unwind" fn crow_step(_: Object, crow: Object) -> i32 {
        crow.addr() as i32
    }
    extern "system-unwind" fn no_set(_: Object, _: Object, _: i32) {}

    /// O corvo que levanta voo (5) já tem a marca ligada. Contado como morto, o tiro que o derruba depois não era novidade para ninguém.
    #[test]
    fn a_beast_that_flees_is_not_a_dead_one() {
        for fickle in ["GmCrow", "GmMouse"] {
            assert!(ONCE.contains(&(fickle, Dies("Die"))), "{fickle}");
        }
        let (step, dead) = (crow_step as Number, 7);
        assert!(!is_dead(step, dead, 5) && is_dead(step, dead, 7) && !is_dead(step, dead, 8));
    }

    fn is_dead(step: Number, dead: i32, now: usize) -> bool {
        let how = Way::Dies {
            set: no_set,
            step,
            dead,
        };
        how.is_dead(std::ptr::null_mut(), std::ptr::without_provenance_mut(now)) == Some(true)
    }

    #[test]
    fn a_trap_is_spent_by_who_disarms_it_or_falls_in_it() {
        // Os passos do banco do jogo. Mina: espera, estoura, a pessoa se abaixa, desarma, feito, escondida.
        let mine = [false, true, false, true, true, false];
        // Urso: espera, morde, fecha, fechada, escondida, morde o parceiro, resgate, um inimigo arma de novo.
        let bear = [false, false, true, true, false, false, false, false];
        for (step, spent) in (0..).zip(mine) {
            assert_eq!(Trap::Mine.is_spent(step), spent, "mina {step}");
        }
        for (step, spent) in (0..).zip(bear) {
            assert_eq!(Trap::Bear.is_spent(step), spent, "urso {step}");
        }
        // Barril: espera, estoura, desfeito.
        for (step, spent) in (0..).zip([false, true, true]) {
            assert_eq!(Trap::Drum.is_spent(step), spent, "barril {step}");
        }
    }

    #[test]
    fn what_comes_and_goes_by_itself_is_no_mark() {
        for own in [
            "GmLaserTrap",
            "GmQTELaserTrap",
            "GmWallTrap",
            "GmDrillTrap",
            "GmIceAxeTrapControll",
        ] {
            let is_in = |all: &[&str]| all.contains(&own);
            assert!(
                !is_once(own) && !is_in(HOLDERS) && !TRAPS.iter().any(|t| t.0 == own),
                "{own}"
            );
        }
    }

    #[test]
    fn beside_a_door_is_on_the_same_floor() {
        let door = [10.0, 5.0, 0.0];
        assert!(is_by(door, [10.8, 5.1, 0.6]));
        assert!(!is_by(door, [13.0, 5.0, 0.0]), "longe");
        assert!(!is_by(door, [10.0, 8.0, 0.0]), "no andar de cima");
    }

    #[test]
    fn the_far_away_is_read_whole_once_and_then_in_turns() {
        let mut t = Things::default();
        assert!(!t.whole, "a primeira pergunta da sala lê tudo");
        t.whole = true;
        t.turn = 9;
        t.forget();
        assert!(!t.whole && t.turn == 0);
        // Todos os pedaços juntos são o mapa inteiro.
        let all: Vec<u32> = (0..1000).collect();
        let part = |turn| all.iter().skip(turn).step_by(TURNS);
        let mut seen: Vec<u32> = (0..TURNS).flat_map(part).copied().collect();
        seen.sort_unstable();
        assert_eq!(seen, all);
    }

    #[test]
    fn what_a_friend_did_far_away_is_done_here_too() {
        let mut t = Things::default();
        t.owed.insert(5);
        assert!(t.is_done(5) && !t.is_done(6));
        t.forget();
        assert!(!t.is_done(5));
    }
}
