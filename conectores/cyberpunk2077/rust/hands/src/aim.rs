//! O tiro do jogador sai pela mão direita.
//!
//! O jogo decide onde a bala acerta com um raio: posição, direção e alcance ficam num quadro de dados do disparo, e a
//! função do raio só lê dali. Antes de ela rodar, a posição vira a da mão, e a direção gira do meio da tela para onde a
//! mão aponta. Cada chumbinho mantém o seu desvio, então a abertura da arma continua a do jogo.

use mb_vr::math::Vec3;
pub use mb_vr_hands::aim::{Ray, from_hand, pointing, steady};

/// Nome no formato do jogo.
pub use mb_vr_hands::skeleton::name;

const PLAYER_OWNED: u64 = name("playerOwnedWeapon");
const WEAPON: u64 = name("weaponItemRecord");
const POSITION: u64 = name("position");
const FORWARD: u64 = name("forward");

/// Quadro de dados de um efeito: nomes em `+0x48`, quantidade em `+0x54` e valores em `+0x58`.
#[repr(C)]
struct Board {
    _head: [u8; 0x48],
    names: *const u64,
    _capacity: u32,
    count: u32,
    values: *mut Entry,
}

/// Um valor: o tipo, e o conteúdo ali mesmo (bit 0 ligado) ou um ponteiro para ele.
#[repr(C)]
struct Entry {
    kind: usize,
    inline: [usize; 2],
}

const _: () = assert!(size_of::<Entry>() == 24 && std::mem::offset_of!(Board, values) == 0x58);

impl Entry {
    fn data(&mut self) -> *mut u8 {
        if self.kind & 1 != 0 {
            self.inline.as_mut_ptr().cast()
        } else {
            std::ptr::with_exposed_provenance_mut(self.inline[0])
        }
    }
}

/// A posição e a direção de um tiro do jogador, no próprio quadro do jogo.
pub struct Shot {
    position: *mut [f32; 4],
    forward: *mut [f32; 4],
}

impl Shot {
    /// O tiro em `board`, ou `None` se o raio for de outra pessoa ou de outra coisa.
    ///
    /// # Safety
    /// `board` é nulo ou um quadro de dados vivo do jogo, que nenhuma outra thread muda enquanto o [`Shot`] existir.
    pub unsafe fn find(board: *mut u8) -> Option<Self> {
        if board.is_null() {
            return None;
        }
        // SAFETY: contrato desta função.
        let board = unsafe { &*board.cast::<Board>() };
        // O disparo tem uns 24 valores; o limite é só contra lixo.
        if board.names.is_null() || board.values.is_null() || !(4..=256).contains(&board.count) {
            return None;
        }
        // SAFETY: os vetores têm `count` itens.
        let names = unsafe { std::slice::from_raw_parts(board.names, board.count as usize) };
        let entry = |name: u64| {
            let i = names.iter().position(|n| *n == name)?;
            // SAFETY: `i` está dentro dos dois vetores.
            let e = unsafe { &mut *board.values.add(i) };
            let data = e.data();
            (e.kind & !1 != 0 && !data.is_null()).then_some((e.kind & !1, data))
        };
        let (_, mine) = entry(PLAYER_OWNED)?;
        entry(WEAPON)?;
        // SAFETY: um booleano do jogo tem 1 byte.
        if unsafe { mine.read() } != 1 {
            return None;
        }
        let ((a, position), (b, forward)) = (entry(POSITION)?, entry(FORWARD)?);
        (a == b).then_some(Self {
            position: position.cast(),
            forward: forward.cast(),
        })
    }

    pub fn read(&self) -> Ray {
        // SAFETY: contrato de `find`: os dois são vetores de 4 números.
        let (p, f) = unsafe {
            (
                self.position.read_unaligned(),
                self.forward.read_unaligned(),
            )
        };
        Ray {
            position: Vec3::new(p[0], p[1], p[2]),
            forward: Vec3::new(f[0], f[1], f[2]),
        }
    }

    pub fn write(&self, ray: Ray) {
        let (p, f) = (ray.position, ray.forward);
        // SAFETY: idem.
        unsafe {
            self.position.write_unaligned([p.x, p.y, p.z, 1.0]);
            self.forward.write_unaligned([f.x, f.y, f.z, 0.0]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_the_games() {
        assert_eq!(PLAYER_OWNED, 0x8CB4_C089_1BD2_55ED);
        assert_eq!(FORWARD, 0x1E65_942E_132F_4F7A);
    }

    #[test]
    fn only_the_players_weapon_is_found() {
        let mut mine = 1u64;
        let mut vectors = [[1.0f32, 2.0, 3.0, 1.0], [0.0, 1.0, 0.0, 0.0]];
        let [position, forward] = vectors
            .each_mut()
            .map(|v| v.as_mut_ptr().expose_provenance());
        let names = [name("range"), PLAYER_OWNED, FORWARD, WEAPON, POSITION];
        let entry = |kind: usize, value: usize| Entry {
            kind,
            inline: [value, 0],
        };
        let mut values = [
            entry(0x101, 5),
            entry(0x200, (&raw mut mine).expose_provenance()),
            entry(0x300, forward),
            entry(0x401, 7),
            entry(0x300, position),
        ];
        let mut board = Board {
            _head: [0; 0x48],
            names: names.as_ptr(),
            _capacity: 5,
            count: 5,
            values: values.as_mut_ptr(),
        };
        // SAFETY: o quadro acima tem o formato certo e só esta thread o usa.
        let find = |b: &mut Board| unsafe { Shot::find((&raw mut *b).cast()) };
        let shot = find(&mut board).unwrap();
        let ray = shot.read();
        assert_eq!(ray.position, Vec3::new(1.0, 2.0, 3.0));
        shot.write(Ray {
            position: ray.forward,
            forward: ray.position,
        });
        assert_eq!(shot.read().forward, Vec3::new(1.0, 2.0, 3.0));
        mine = 0;
        std::hint::black_box(&mut mine);
        assert!(find(&mut board).is_none(), "tiro de outra pessoa");
        board.count = 4;
        assert!(find(&mut board).is_none(), "sem posição");
        board.count = 1000;
        assert!(find(&mut board).is_none());
        // SAFETY: nulo é aceito.
        assert!(unsafe { Shot::find(std::ptr::null_mut()) }.is_none());
    }
}
