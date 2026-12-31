//! A sessão dentro do jogo: confere a versão, espera o jogo abrir, lê numa thread própria e publica pelo `mb-shim`.
//!
//! Nada aqui escreve no jogo nem roda na thread dele; quem age é o [`ActionSource`]. TODO(fase-11, cyberpunk): se aparecer leitura pela metade, mover a
//! coleta para o tick do motor (`GameVersion::tick`).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use mb_shim::link::{Identity, Link, STATE_CONNECTED, plain_result, string_value};
use mb_shim::v1::{
    Capability, Command, CommandResult, EntityState, ResultCode, Side, VrFrame, VrHapticsRequest,
    command::Op, coop_request::Action,
};
use mb_shim::{config, log, reading, vr_rules};
use mb_vr_rules::{Fired, Rules, Slot};

use crate::game::{Check, Game, Slots};
use crate::memory::{Memory, ProcessMemory, module_base};
use crate::rtti::Rtti;
use crate::state::{self, GAME_ID, Tracker};
use crate::version::{self, GameVersion};

const TICK: Duration = Duration::from_millis(50);
const SCAN_EVERY: Duration = Duration::from_millis(500);
const EQUIPMENT_EVERY: Duration = Duration::from_secs(1);
/// Um gesto rápido precisa de umas 60 leituras por segundo.
const VR_TICK: Duration = Duration::from_millis(11);
const RETRY: Duration = Duration::from_secs(1);
const LOG_EVERY: Duration = Duration::from_secs(30);
/// NPCs publicados: até esta distância do jogador e esta quantidade.
pub const NPC_RADIUS_M: f64 = 100.0;
pub const NPC_LIMIT: usize = 200;

/// O VR deste jogo, para a API `vr.*`.
pub trait VrSource: Send + Sync {
    /// Cabeça, mãos e botões de agora. Desligado, só o estado, com o motivo.
    fn frame(&self) -> VrFrame;
    fn haptics(&self, request: &VrHapticsRequest) -> Result<(), String>;
    /// A capacidade `vr.rules`, com as ações e os gestos do jogo. `None` = não aceita regras.
    fn rules(&self) -> Option<Capability> {
        None
    }
    /// De onde ler as regras dos projetos; `None` = acabou.
    fn follow_rules(&self, _slot: Option<Arc<Slot>>) {}
    /// As regras que saíram desde a última vez e que são de um projeto.
    fn take_fired(&self, _each: &mut dyn FnMut(&Rules, Fired)) {}
}

/// As ações no jogo (criar personagem, mover, teleportar).
pub trait ActionSource: Send + Sync {
    fn capabilities(&self) -> Vec<Capability>;
    /// Executa e responde. Pode demorar: roda em thread própria. `None` = não é uma ação daqui.
    fn execute(&self, command: &Command) -> Option<CommandResult>;
    /// Acrescenta o que só ele sabe a uma entidade lida: qual foi criada por script, e com que nome.
    fn describe(&self, _entity: &mut EntityState) {}
    /// A leitura acabou: `describe` já viu todos os que estão por perto agora.
    fn seen(&self) {}
    /// Os scripts foram embora (a conexão caiu ou o jogo fecha): desfaz o que eles criaram.
    fn release(&self) {}
    /// Um comando chegou. É chamado na ordem de chegada, antes das filas, e não pode demorar; o número volta em [`Self::run`].
    fn arrive(&self, _command: &Command) -> u64 {
        0
    }
    /// [`Self::execute`] com o número que `arrive` deu.
    fn run(&self, command: &Command, _turn: u64) -> Option<CommandResult> {
        self.execute(command)
    }
    /// Os scripts foram embora, também na ordem de chegada; o número volta em [`Self::clean`].
    fn leave(&self) -> u64 {
        0
    }
    /// [`Self::release`] com o número que `leave` deu.
    fn clean(&self, _turn: u64) {
        self.release();
    }
    /// Roda numa thread própria enquanto a sessão existir, para quem age sem ser chamado (o co-op).
    fn live(&self, _link: &Link, _stop: &AtomicBool) {}
}

/// O que a DLL informa.
#[derive(Clone, Default)]
pub struct Options {
    /// Id da instância (um por execução do jogo; dá nome à memória compartilhada).
    pub instance_id: String,
    pub shim_version: String,
    /// `modbridge.toml` ao lado da DLL.
    pub config_path: Option<PathBuf>,
    pub log_path: Option<PathBuf>,
    /// Endereço do Game Link; `None` = variável de ambiente, arquivo ou padrão.
    pub address: Option<String>,
    /// Pasta do despejo de tipos; só vale em compilação de debug.
    pub dump_dir: Option<PathBuf>,
    /// `None` = sem as capacidades `vr.*`.
    pub vr: Option<Arc<dyn VrSource>>,
    /// `None` = só leitura.
    pub actions: Option<Arc<dyn ActionSource>>,
}

/// Sessão em andamento. Soltar encerra e espera a thread.
pub struct Session {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Session {
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            t.thread().unpark();
            let _ = t.join();
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Liga a leitura. Chamar uma vez, fora da trava do carregador (nunca no `DllMain`). Lê o executável do disco para
/// conferir o SHA-256, então leva uma fração de segundo. Versão desconhecida = `Err`, e nada é ligado.
pub fn start(options: Options) -> Result<Session, String> {
    let exe = std::env::current_exe().map_err(|e| format!("não achei o executável: {e}"))?;
    let file =
        std::fs::read(&exe).map_err(|e| format!("não consegui ler {}: {e}", exe.display()))?;
    let sha = version::sha256_hex(&file);
    let v = version::find(&sha)
        .ok_or_else(|| format!("versão desconhecida do jogo (SHA-256 {sha})"))?;
    drop(file);
    let base = module_base();
    check_loaded(&ProcessMemory, base, v)?;
    spawn(ProcessMemory, base, v, options)
}

/// A parte de [`start`] depois de conferida a versão, sobre qualquer memória.
pub fn spawn<M>(
    mem: M,
    base: u64,
    v: &'static GameVersion,
    options: Options,
) -> Result<Session, String>
where
    M: Memory + Copy + Send + 'static,
{
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let thread = std::thread::Builder::new()
        .name("modbridge-leitura".into())
        .spawn(move || {
            // Um pânico aqui não pode derrubar o jogo.
            let run = std::panic::AssertUnwindSafe(|| run(mem, base, v, options, &flag));
            if std::panic::catch_unwind(run).is_err() {
                tracing::error!("a leitura do jogo parou por um erro interno");
            }
        })
        .map_err(|e| format!("não criei a thread de leitura: {e}"))?;
    Ok(Session {
        stop,
        thread: Some(thread),
    })
}

/// O executável carregado é o mesmo do disco? (o jogo pode ter sido atualizado depois de aberto)
pub fn check_loaded<M: Memory>(mem: &M, base: u64, v: &GameVersion) -> Result<(), String> {
    let stamp = mem
        .u32(base + 0x3C)
        .and_then(|pe| mem.u32(base + u64::from(pe) + 8));
    if stamp == Some(v.timestamp) {
        Ok(())
    } else {
        Err(format!("o executável carregado não é o {}", v.name))
    }
}

fn sleep(stop: &AtomicBool, time: Duration) {
    if !stop.load(Ordering::SeqCst) {
        std::thread::park_timeout(time);
    }
}

/// Espera o sistema de tipos e os scripts; `None` = parar.
fn attach<M: Memory + Copy>(
    mem: M,
    base: u64,
    v: &'static GameVersion,
    stop: &AtomicBool,
) -> Option<Game<M>> {
    let mut last = "";
    while !stop.load(Ordering::SeqCst) {
        let waiting = match Rtti::open(mem, base, v) {
            Err(e) => {
                tracing::error!("leitura desligada: {e}");
                return None;
            }
            Ok(None) => "sistema de tipos ainda não iniciado",
            Ok(Some(rtti)) => {
                let mut game = Game::new(rtti, v);
                match game.check() {
                    Check::Ready => {
                        tracing::info!(
                            "Cyberpunk 2077 {}: {} tipos conferidos",
                            v.name,
                            game.rtti.type_count()
                        );
                        return Some(game);
                    }
                    Check::Waiting(why) => why,
                    Check::Mismatch(why) => {
                        tracing::error!("leitura desligada: {why}");
                        return None;
                    }
                }
            }
        };
        if waiting != last {
            tracing::info!("esperando o jogo: {waiting}");
            last = waiting;
        }
        sleep(stop, RETRY);
    }
    None
}

const VR_CAPABILITIES: &[&str] = &[
    "vr.status",
    "vr.pose",
    "vr.input",
    "vr.haptics",
    "vr.gesture",
];

/// Capacidades: só as que este código responde.
pub fn capabilities(vr: bool) -> Vec<Capability> {
    let axes = [
        ("up_axis", string_value("z")),
        (
            "convention",
            string_value(
                "yaw em graus, 0 = +y, 90 = +x, horário visto de cima; pitch negativo = para cima",
            ),
        ),
    ];
    let world = ["player.query", "npc.query"].map(|name| Capability {
        name: name.into(),
        version: 1,
        params: axes
            .iter()
            .map(|(k, v)| ((*k).to_string(), v.clone()))
            .collect(),
    });
    let vr = if vr { VR_CAPABILITIES } else { &[] };
    let vr = vr.iter().map(|name| Capability {
        name: (*name).into(),
        version: 1,
        ..Capability::default()
    });
    world.into_iter().chain(vr).collect()
}

/// Endereço, log e avisos: opções da DLL, `modbridge.toml` e ambiente, com as regras do `mb-shim`.
fn settings(options: &Options) -> config::Resolved {
    let text = |p: &Option<PathBuf>| p.as_ref().map(|p| p.display().to_string());
    let cfg = config::CreateConfig {
        game: GAME_ID.into(),
        game_version: String::new(),
        shim_version: String::new(),
        instance_id: String::new(),
        side: None,
        address: options.address.clone(),
        config_path: text(&options.config_path),
        log_path: text(&options.log_path),
        capabilities: Vec::new(),
        hello_extra: HashMap::new(),
    };
    config::resolve(&cfg, std::env::var(config::ENV_ADDRESS).ok())
}

fn connect(options: &Options, settings: config::Resolved, v: &GameVersion) -> Link {
    let id = Identity {
        game: GAME_ID.into(),
        game_version: v.name.into(),
        shim_version: options.shim_version.clone(),
        instance_id: options.instance_id.clone(),
        side: Side::Both,
        process_id: std::process::id(),
    };
    Link::start(
        id,
        settings.address,
        settings.enabled,
        {
            let mut all = capabilities(options.vr.is_some());
            all.extend(options.vr.iter().filter_map(|vr| vr.rules()));
            all.extend(options.actions.iter().flat_map(|a| a.capabilities()));
            all
        },
        HashMap::new(),
    )
}

/// Relógio de tarefas periódicas.
struct Every(Duration, Option<Instant>);

impl Every {
    fn due(&mut self) -> bool {
        let due = self.1.is_none_or(|t| t.elapsed() >= self.0);
        if due {
            self.1 = Some(Instant::now());
        }
        due
    }
}

/// Lê jogador e NPCs. O jogador vem primeiro.
pub struct Collector {
    scan: Every,
    equipment: Every,
    slots: Option<std::collections::BTreeMap<String, Slots>>,
}

impl Default for Collector {
    fn default() -> Self {
        Collector {
            scan: Every(SCAN_EVERY, None),
            equipment: Every(EQUIPMENT_EVERY, None),
            slots: None,
        }
    }
}

impl Collector {
    /// Vazio = sem jogador (menu, carregando).
    pub fn collect<M: Memory>(&mut self, game: &Game<M>) -> Vec<EntityState> {
        let with_equipment = self.equipment.due();
        let Some(mut player) = game.player(with_equipment) else {
            return Vec::new();
        };
        if player.equipment.is_some() {
            self.slots.clone_from(&player.equipment);
        } else {
            player.equipment.clone_from(&self.slots);
        }
        if self.scan.due() {
            game.scan();
        }
        let near = game.npcs(
            player.entity.position,
            player.entity.id,
            NPC_RADIUS_M,
            NPC_LIMIT,
        );
        std::iter::once(state::player(&player))
            .chain(near.iter().map(state::npc))
            .collect()
    }
}

fn run<M: Memory + Copy>(
    mem: M,
    base: u64,
    v: &'static GameVersion,
    options: Options,
    stop: &AtomicBool,
) {
    let settings = settings(&options);
    if let Err(e) = log::configure(settings.log_path.as_deref(), settings.log_level) {
        tracing::warn!("sem arquivo de log: {e}");
    }
    for w in &settings.warnings {
        tracing::warn!("{w}");
    }
    let Some(game) = attach(mem, base, v, stop) else {
        return;
    };
    #[cfg(debug_assertions)]
    if let Some(dir) = &options.dump_dir {
        match crate::dump::write(&game.rtti, dir, v) {
            Ok(path) => tracing::info!("tipos gravados em {}", path.display()),
            Err(e) => tracing::warn!("despejo de tipos não gravado: {e}"),
        }
    }
    let mut link = connect(&options, settings, v);
    let player = Mutex::new(None);
    if let Some(vr) = &options.vr {
        vr.follow_rules(Some(link.vr_rules()));
    }
    std::thread::scope(|threads| {
        if let Some(vr) = &options.vr {
            let (link, player) = (&link, &player);
            let publish = move || publish_vr(link, vr.as_ref(), player, stop);
            let named = std::thread::Builder::new().name("modbridge-vr-api".into());
            if let Err(e) = named.spawn_scoped(threads, publish) {
                tracing::error!("API de VR desligada: não criei a thread: {e}");
            }
        }
        let actions = options.actions.as_deref();
        if let Some(a) = actions {
            let link = &link;
            let named = std::thread::Builder::new().name("modbridge-coop".into());
            if let Err(e) = named.spawn_scoped(threads, move || a.live(link, stop)) {
                tracing::error!("co-op desligado: não criei a thread: {e}");
            }
        }
        let queue = actions.and_then(|a| {
            let work = Work::start(threads, a, &link);
            work.map_err(|e| tracing::error!("ações desligadas: não criei a thread: {e}"))
                .ok()
        });
        let vr = options.vr.as_deref();
        publish_world(&link, &game, vr, &player, queue.as_ref(), stop);
    });
    if let Some(vr) = &options.vr {
        vr.follow_rules(None);
    }
    link.shutdown("jogo encerrando");
}

/// Manda cada quadro do VR (desligado, só quando o estado muda) e os eventos das regras. `player` = o id do jogador.
fn publish_vr(link: &Link, vr: &dyn VrSource, player: &Mutex<Option<String>>, stop: &AtomicBool) {
    let mut last = None;
    while !stop.load(Ordering::SeqCst) {
        let frame = vr.frame();
        let who = player
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        vr.take_fired(&mut |rules, fired| {
            if let Some(who) = &who {
                link.emit_event(vr_rules::event(rules, fired, &frame, who));
            }
        });
        let active = frame.status.as_ref().is_some_and(|s| s.active);
        if active || last != frame.status {
            last.clone_from(&frame.status);
            link.send_vr_frame(frame);
        }
        std::thread::sleep(VR_TICK);
    }
}

/// O que uma thread de ações recebe.
enum Job {
    /// Com o número da chegada.
    Command(Box<Command>, u64),
    Release(u64),
}

/// As filas das ações: uma ordem lenta não pode segurar a leitura, e criar (que espera o personagem aparecer) não pode
/// segurar as outras ordens. Soltar encerra as duas threads.
struct Work<'a> {
    source: &'a dyn ActionSource,
    orders: Sender<Job>,
    spawns: Sender<Job>,
}

impl<'a> Work<'a> {
    fn start<'s>(
        threads: &'s std::thread::Scope<'s, '_>,
        source: &'s dyn ActionSource,
        link: &'s Link,
    ) -> std::io::Result<Work<'a>>
    where
        's: 'a,
    {
        let worker = |name: &str| {
            let (send, receive) = channel();
            let run = move || {
                for job in receive {
                    match job {
                        Job::Command(c, turn) => link.send_result(run_action(source, &c, turn)),
                        Job::Release(turn) => source.clean(turn),
                    }
                }
            };
            std::thread::Builder::new()
                .name(name.into())
                .spawn_scoped(threads, run)
                .map(|_| send)
        };
        Ok(Work {
            source,
            orders: worker("modbridge-acoes")?,
            spawns: worker("modbridge-criar")?,
        })
    }

    fn push(&self, command: Command) {
        let queue = match &command.op {
            Some(Op::SpawnEntity(_) | Op::SpawnCompanion(_)) => &self.spawns,
            Some(Op::Coop(c)) if matches!(c.action, Some(Action::PuppetSpawn(_))) => &self.spawns,
            _ => &self.orders,
        };
        let turn = self.source.arrive(&command);
        let _ = queue.send(Job::Command(Box::new(command), turn));
    }

    fn release(&self) {
        // Na fila de criar: o que já estava pedido aparece antes, e sai junto.
        let _ = self.spawns.send(Job::Release(self.source.leave()));
    }
}

fn run_action(source: &dyn ActionSource, command: &Command, turn: u64) -> CommandResult {
    let id = command.request_id;
    let run = std::panic::AssertUnwindSafe(|| source.run(command, turn));
    match std::panic::catch_unwind(run) {
        Ok(Some(result)) => CommandResult {
            request_id: id,
            ..result
        },
        Ok(None) => plain_result(
            id,
            ResultCode::Unsupported,
            "o Cyberpunk ainda não faz esta ação",
        ),
        Err(_) => plain_result(id, ResultCode::Error, "a ação falhou por um erro interno"),
    }
}

/// O que esta leitura responde sozinha.
fn is_reading(op: Option<&Op>) -> bool {
    matches!(
        op,
        Some(Op::GetPlayers(_) | Op::ListNpcs(_) | Op::GetNpc(_))
    )
}

fn publish_world<M: Memory>(
    link: &Link,
    game: &Game<M>,
    vr: Option<&dyn VrSource>,
    known: &Mutex<Option<String>>,
    work: Option<&Work>,
    stop: &AtomicBool,
) {
    let mut connected = false;
    let mut collector = Collector::default();
    let mut tracker = Tracker::default();
    let mut notice = Every(LOG_EVERY, None);
    let mut playing = false;
    let mut who = None;
    while !stop.load(Ordering::SeqCst) {
        let started = Instant::now();
        let captured_us = unix_us();
        let mut now = collector.collect(game);
        if let Some(work) = work {
            now.iter_mut().for_each(|e| work.source.describe(e));
            work.source.seen();
        }
        let was = std::mem::replace(&mut connected, link.state() == STATE_CONNECTED);
        if let Some(work) = work.filter(|_| was && !connected) {
            work.release();
        }
        if now.is_empty() == playing {
            playing = !playing;
            tracing::info!(
                "{}",
                if playing {
                    "jogador encontrado"
                } else {
                    "sem jogador"
                }
            );
        }
        if !playing && notice.due() {
            tracing::info!("esperando o jogador: {}", game.diagnose());
        }
        let player = now
            .first()
            .and_then(|e| e.r#ref.as_ref())
            .map(|r| r.id.clone());
        if vr.is_some() && player != who {
            link.recognize_vr_gestures(player.as_deref());
            known
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone_from(&player);
            who = player;
        }
        while let Some(command) = link.poll_command() {
            link.send_result(match (&command.op, vr) {
                (Some(Op::VrHaptics(r)), Some(vr)) => match vr.haptics(r) {
                    Ok(()) => plain_result(command.request_id, ResultCode::Ok, ""),
                    Err(e) => plain_result(command.request_id, ResultCode::Unavailable, &e),
                },
                (op, _) => match work.filter(|_| !is_reading(op.as_ref())) {
                    Some(work) => {
                        work.push(command);
                        continue;
                    }
                    None => reading::answer(&command, &now),
                },
            });
        }
        if link.state() == STATE_CONNECTED {
            let full = link.take_resync();
            match tracker.diff(now, full) {
                Some(mut s) => {
                    s.captured_us = captured_us;
                    // `capture_cost_us` fica 0: a leitura não usa a thread do jogo.
                    link.send_snapshot(s);
                }
                None => link.state_unchanged(captured_us),
            }
        }
        sleep(
            stop,
            TICK.saturating_sub(started.elapsed())
                .max(Duration::from_millis(5)),
        );
    }
    if let Some(work) = work {
        work.release();
    }
}

fn unix_us() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_micros() as i64)
}
