//! O boneco que é retirado, ou pedido de novo, antes de acabar de nascer.

mod falso;

use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use falso::{Fake, Game, ME};
use mb_cyberpunk_coop::Coop;
use mb_cyberpunk_rtti::session::ActionSource;
use mb_shim::v1::command::Op;
use mb_shim::v1::coop_request::Action;
use mb_shim::v1::{
    Command, CommandResult, CoopPuppetRemove, CoopPuppetSpawn, CoopRequest, CoopReset, ResultCode,
    Vec3,
};

const KEY: u32 = 2 << 24 | 1;
const BIRTH: Duration = Duration::from_millis(200);

/// As duas filas da sessão: criar numa, o resto na outra. O número sai na chegada.
struct Table {
    fake: Fake,
    coop: Arc<Coop<Fake>>,
}

type Reply = JoinHandle<ResultCode>;

impl Table {
    fn new() -> Table {
        let (fake, coop) = Game::alone([0.0; 3], Vec::new());
        fake.world().birth = BIRTH;
        // A leitura e os passos, que no jogo são da sessão.
        let (eyes, weak) = (fake.clone(), Arc::downgrade(&coop));
        falso::read(&coop, &eyes);
        std::thread::spawn(move || {
            while let Some(coop) = weak.upgrade() {
                falso::read(&coop, &eyes);
                coop.step();
                drop(coop);
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        Table { fake, coop }
    }

    fn arrive(&self, action: Action) -> (Command, u64) {
        let request = CoopRequest {
            action: Some(action),
            ..CoopRequest::default()
        };
        let command = Command {
            op: Some(Op::Coop(request)),
            ..Command::default()
        };
        let turn = self.coop.arrive(&command);
        (command, turn)
    }

    fn run(&self, (command, turn): (Command, u64)) -> ResultCode {
        code(self.coop.run(&command, turn))
    }

    /// A fila de criar, com os pedidos já na espera.
    fn births(&self, all: Vec<(Command, u64)>) -> Vec<Reply> {
        let mut before: Option<Arc<std::sync::Barrier>> = None;
        let mut replies = Vec::new();
        for (command, turn) in all {
            let coop = self.coop.clone();
            let wait = before.take();
            let done = Arc::new(std::sync::Barrier::new(2));
            before = Some(done.clone());
            replies.push(std::thread::spawn(move || {
                if let Some(wait) = wait {
                    wait.wait();
                }
                let code = code(coop.run(&command, turn));
                // O último não tem quem o espere.
                std::thread::spawn(move || done.wait());
                code
            }));
        }
        replies
    }

    fn until(&self, what: &str, ready: impl Fn(&falso::World) -> bool) {
        let limit = Instant::now() + Duration::from_secs(5);
        while !ready(&self.fake.world()) {
            assert!(Instant::now() < limit, "não veio: {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Os corpos em cena, depois de dar tempo a quem ainda vai sair.
    fn bodies(&self) -> Vec<String> {
        std::thread::sleep(Duration::from_millis(150));
        let world = self.fake.world();
        let all = world.npcs.iter().filter(|(id, _)| **id != ME);
        all.map(|(_, n)| n.name.clone()).collect()
    }
}

fn code(result: Option<CommandResult>) -> ResultCode {
    result.expect("é do co-op").code()
}

fn spawn(key: u32, name: &str) -> Action {
    Action::PuppetSpawn(CoopPuppetSpawn {
        key,
        name: name.into(),
        position: Some(Vec3::default()),
        ..CoopPuppetSpawn::default()
    })
}

fn remove() -> Action {
    Action::PuppetRemove(CoopPuppetRemove { key: KEY })
}

fn all(replies: Vec<Reply>) -> Vec<ResultCode> {
    replies.into_iter().map(|r| r.join().unwrap()).collect()
}

#[test]
fn retirado_na_espera_nem_nasce() {
    let t = Table::new();
    let queue = vec![t.arrive(spawn(9, "Bia")), t.arrive(spawn(KEY, "Ana"))];
    let replies = t.births(queue);
    t.until("a Bia nascendo", |w| w.births == 1);
    assert_eq!(t.run(t.arrive(remove())), ResultCode::Ok);
    assert_eq!(all(replies), [ResultCode::Ok, ResultCode::Unavailable]);
    assert_eq!((t.bodies(), t.fake.world().births), (vec!["Bia".into()], 1));
}

#[test]
fn retirado_enquanto_nasce_nao_fica() {
    let t = Table::new();
    let replies = t.births(vec![t.arrive(spawn(KEY, "Ana"))]);
    t.until("a Ana nascendo", |w| w.births == 1);
    assert_eq!(t.run(t.arrive(remove())), ResultCode::Ok);
    assert_eq!(all(replies), [ResultCode::Unavailable]);
    assert!(t.bodies().is_empty());
}

#[test]
fn o_fim_da_sala_retira_quem_nasce_e_quem_espera() {
    let t = Table::new();
    let queue = vec![t.arrive(spawn(9, "Bia")), t.arrive(spawn(KEY, "Ana"))];
    let replies = t.births(queue);
    t.until("a Bia nascendo", |w| w.births == 1);
    let reset = t.arrive(Action::Reset(CoopReset::default()));
    assert_eq!(t.run(reset), ResultCode::Ok);
    let gone = ResultCode::Unavailable;
    assert_eq!(all(replies), [gone, gone]);
    assert!(t.bodies().is_empty());
}

#[test]
fn quem_sai_e_volta_fica_com_o_corpo_novo() {
    let t = Table::new();
    let first = t.arrive(spawn(KEY, "velho"));
    let running = t.births(vec![first]);
    t.until("o velho nascendo", |w| w.births == 1);
    let (away, back) = (t.arrive(remove()), t.arrive(spawn(KEY, "novo")));
    assert_eq!(all(running), [ResultCode::Unavailable]);
    assert_eq!(t.run(back), ResultCode::Ok);
    // A outra fila se atrasou: o pedido de sair é de antes do corpo novo.
    assert_eq!(t.run(away), ResultCode::Ok);
    assert_eq!(t.bodies(), ["novo"]);
    assert_eq!(t.run(t.arrive(remove())), ResultCode::Ok);
    assert!(t.bodies().is_empty());
}

#[test]
fn o_fim_atrasado_nao_leva_o_corpo_da_sala_seguinte() {
    let t = Table::new();
    let end = t.arrive(Action::Reset(CoopReset::default()));
    let next = t.arrive(spawn(KEY, "novo"));
    assert_eq!(t.run(next), ResultCode::Ok);
    assert_eq!(t.run(end), ResultCode::Ok);
    assert_eq!(t.bodies(), ["novo"]);
}
