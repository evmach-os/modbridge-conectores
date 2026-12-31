//! Em que lugar do corpo fica cada arma: a arrumação comum, ou a que a pessoa escolheu tocando nela no painel da palma.
//!
//! O toque só muda o lugar no corpo. A mão, os atalhos do jogo e o save ficam como estão: a escolha vai para um arquivo nosso.

use std::path::PathBuf;
use std::sync::{Mutex, OnceLock, PoisonError};

use mb_vr_hands::body::Place;
use mb_vr_hands::holster::{Piece, Size, arrange};
use mb_vr_hands::rack::{Racks, Tap, Weapon, mark};

/// Na ordem dos lugares do `carry`, que é a de [`arrange`].
pub const ROOM: [Place; 4] = [
    Place::Shoulder,
    Place::OtherShoulder,
    Place::Hip,
    Place::OtherHip,
];
/// O jogo não diz de que partida é o save, e nele cada arma só existe uma vez: a chave é o número dela.
const WHO: &str = "re4";

static FILE: OnceLock<PathBuf> = OnceLock::new();
static TAPPED: Mutex<Vec<i32>> = Mutex::new(Vec::new());
/// A arma e o lugar dela, para o painel.
static SHOWN: Mutex<Vec<(i32, Place)>> = Mutex::new(Vec::new());

pub fn set_file(path: PathBuf) {
    let _ = FILE.set(path);
}

pub fn tapped(gun: i32) {
    TAPPED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(gun);
}

pub fn waiting() -> bool {
    !(TAPPED.lock().unwrap_or_else(PoisonError::into_inner)).is_empty()
}

/// A marca curta do lugar desta arma. Vazio = fora do corpo.
pub fn label(gun: i32, left_handed: bool) -> &'static str {
    let shown = SHOWN.lock().unwrap_or_else(PoisonError::into_inner);
    let place = shown.iter().find(|s| s.0 == gun).map(|s| s.1);
    place.map_or("", |p| mark(p, left_handed))
}

#[derive(Default)]
pub struct Places(Option<Racks>);

impl Places {
    /// `guns`: as que a pessoa tem, na ordem do jogo. Devolve a de cada lugar de [`ROOM`]. A escolha é gravada fora do quadro.
    pub fn step(&mut self, guns: &[(i32, Size)], in_hand: i32) -> [Option<i32>; 4] {
        let taps = std::mem::take(&mut *TAPPED.lock().unwrap_or_else(PoisonError::into_inner));
        self.settle(guns, in_hand, &taps)
    }

    fn settle(&mut self, guns: &[(i32, Size)], in_hand: i32, taps: &[i32]) -> [Option<i32>; 4] {
        let file = || FILE.get().cloned().unwrap_or_default();
        let racks = self.0.get_or_insert_with(|| Racks::open(file()));
        let owned: Vec<_> = (guns.iter())
            .map(|(id, size)| Weapon {
                key: *id as u64,
                piece: match size {
                    Size::Short => Piece::Pistol,
                    Size::Long => Piece::Long,
                },
            })
            .collect();
        // A arrumação do jogo só tem lugar para as três primeiras; as outras esperam a pessoa as escolher.
        let first = arrange(std::array::from_fn(|i| guns.get(i).map(|g| g.1)));
        let auto: Vec<_> = (0..guns.len())
            .map(|i| first.iter().position(|a| *a == Some(i)).map(|p| ROOM[p]))
            .collect();
        let mut now = racks.of(WHO).places(&owned, &auto);
        let mut changed = false;
        for tap in taps {
            let hand = (in_hand > 0).then_some(in_hand as u64);
            let rack = racks.of(WHO);
            changed |= rack
                .tap(&owned, &now, &ROOM, hand, *tap as u64, Tap::Toggle)
                .is_some();
            now = rack.places(&owned, &auto);
        }
        if changed {
            let (path, text) = racks.kept();
            mb_loader::later::write(path, text, |e| {
                crate::arms::tell(&format!("não gravei os lugares das armas: {e}"));
            });
        }
        let at = |place| {
            now.iter()
                .position(|n| *n == Some(place))
                .map(|i| guns[i].0)
        };
        *SHOWN.lock().unwrap_or_else(PoisonError::into_inner) = (guns.iter().zip(&now))
            .filter_map(|(g, p)| Some((g.0, (*p)?)))
            .collect();
        ROOM.map(at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tap_swaps_the_places_and_never_the_hand() {
        let dir = std::env::temp_dir().join(format!("mb-lugares-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let open = || Places(Some(Racks::open(dir.join("lugares.txt"))));
        let guns = [
            (4000, Size::Short),
            (4001, Size::Short),
            (4100, Size::Long),
            (4400, Size::Long),
            (4500, Size::Short),
        ];
        let mut places = open();
        // Sem escolha: a arrumação de sempre, com as três primeiras.
        let now = places.settle(&guns, 4000, &[]);
        assert_eq!(now, [Some(4100), None, Some(4000), Some(4001)]);
        // A quarta vai para o ombro livre; a quinta tira a pistola que não está na mão.
        let now = places.settle(&guns, 4000, &[4400, 4500]);
        assert_eq!(now, [Some(4100), Some(4400), Some(4000), Some(4500)]);
        // A da mão não sai do lugar dela, e o que a pessoa não tem não muda nada.
        let now = places.settle(&guns, 4000, &[4000, 9999]);
        assert_eq!(now, [Some(4100), Some(4400), Some(4000), Some(4500)]);
        // Fechar e abrir o jogo mantém a escolha; de novo na mesma arma, ela sai do corpo.
        mb_loader::later::wait();
        let now = open().settle(&guns, -1, &[4100]);
        assert_eq!(now, [None, Some(4400), Some(4000), Some(4500)]);
        mb_loader::later::wait();
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
