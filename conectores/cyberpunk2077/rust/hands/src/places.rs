//! Em que lugar do corpo fica cada uma das três armas equipadas: a arrumação comum, ou a que a pessoa escolheu no painel da palma.
//!
//! O toque só muda o lugar no corpo. O equipamento do jogo e o save ficam como estão: a escolha vai para um arquivo nosso.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering::*};
use std::sync::{Mutex, OnceLock, PoisonError};

use crate::act;
use crate::body::Place;
use crate::holster::{Piece, stow};
use mb_vr_hands::rack::{Moved, Racks, Tap, Weapon, mark};

/// O que o painel recebe quando a pessoa toca em cada arma.
pub const TAPS: [&str; 3] = ["slot.0", "slot.1", "slot.2"];
const ROOM: [Place; 6] = [
    Place::Shoulder,
    Place::OtherShoulder,
    Place::Hip,
    Place::OtherHip,
    Place::Back,
    Place::OtherChest,
];
/// O jogo não diz de que partida é o save. A arma leva um número sorteado, que já separa uma partida da outra.
const WHO: &str = "cyberpunk";

static FILE: OnceLock<PathBuf> = OnceLock::new();
/// Um bit por arma tocada.
static TAPPED: AtomicU8 = AtomicU8::new(0);
static PANEL: Mutex<[Option<Label>; 3]> = Mutex::new([None; 3]);

/// Uma arma no painel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Label {
    pub name: &'static str,
    /// Vazio = fora do corpo.
    pub place: &'static str,
    pub in_hand: bool,
}

pub fn set_file(path: PathBuf) {
    let _ = FILE.set(path);
}

/// Na thread de VR: só anota. `false` = não é uma arma.
pub fn tapped(does: &str) -> bool {
    let at = TAPS.iter().position(|t| *t == does);
    if let Some(i) = at {
        TAPPED.fetch_or(1 << i, AcqRel);
    }
    at.is_some()
}

pub fn panel() -> [Option<Label>; 3] {
    *PANEL.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn waiting() -> bool {
    TAPPED.load(Relaxed) != 0
}

fn name(piece: Piece) -> &'static str {
    match piece {
        Piece::Knife => "Faca",
        Piece::Club => "Arma branca",
        Piece::Great => "Branca pesada",
        Piece::Pistol => "Pistola",
        Piece::Long => "Arma longa",
        Piece::Grenade => "Granada",
    }
}

#[derive(Default)]
pub(crate) struct Places {
    pub racks: Option<Racks>,
    pub at: [Option<Place>; 3],
}

impl Places {
    /// As armas de agora, com a chave de cada uma, e a que está na mão. A escolha é gravada fora do quadro.
    pub fn see(
        &mut self,
        slots: [Option<(Piece, u64)>; 3],
        in_hand: Option<u64>,
    ) -> Result<Option<Moved>, String> {
        let racks = self.racks.get_or_insert_with(|| {
            let file = FILE.get().cloned();
            file.map(Racks::open).unwrap_or_default()
        });
        let auto = stow(slots.map(|s| s.map(|s| s.0)));
        let had = slots.iter().zip(auto).enumerate();
        let had: Vec<_> = had
            .filter_map(|(i, (s, at))| Some((i, (*s)?, at)))
            .collect();
        let owned: Vec<_> = had
            .iter()
            .map(|(_, (piece, key), _)| Weapon {
                key: *key,
                piece: *piece,
            })
            .collect();
        let auto: Vec<_> = had.iter().map(|h| h.2).collect();
        let rack = racks.of(WHO);
        let mut now = rack.places(&owned, &auto);
        let tapped = TAPPED.swap(0, AcqRel);
        let mut moved = None;
        for (i, (_, key), _) in &had {
            if tapped & (1 << i) == 0 {
                continue;
            }
            let did = rack.tap(&owned, &now, &ROOM, in_hand, *key, Tap::Cycle);
            moved = did.or(moved);
            now = rack.places(&owned, &auto);
        }
        self.at = [None; 3];
        let mut panel = [None; 3];
        for ((i, (piece, key), _), place) in had.iter().zip(now) {
            self.at[*i] = place;
            panel[*i] = Some(Label {
                name: name(*piece),
                place: place.map_or("", |p| mark(p, act::fit().left_handed)),
                in_hand: in_hand == Some(*key),
            });
        }
        *PANEL.lock().unwrap_or_else(PoisonError::into_inner) = panel;
        if moved.is_some() && FILE.get().is_some() {
            let (path, text) = racks.kept();
            mb_loader::later::write(path, text, |e| {
                crate::game::failed(format!("não gravei o lugar da arma: {e}"));
            });
        }
        Ok(moved)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tap_only_moves_the_weapon_on_the_body() {
        let slots = [Some((Piece::Pistol, 7)), None, Some((Piece::Long, 9))];
        let mut places = Places::default();
        places.see(slots, None).unwrap();
        assert_eq!(places.at, [Some(Place::Hip), None, Some(Place::Shoulder)]);
        assert!(tapped("slot.0") && !tapped("heal") && waiting());
        let moved = places.see(slots, Some(9)).unwrap();
        assert_eq!(moved, Some(Moved::To(Place::OtherHip)));
        assert_eq!(
            places.at,
            [Some(Place::OtherHip), None, Some(Place::Shoulder)]
        );
        let [pistol, none, long] = panel();
        assert_eq!((pistol.unwrap().place, none), ("quadril E", None));
        assert!(long.unwrap().in_hand);
        // A da mão, e um lugar sem arma, não fazem nada.
        tapped("slot.1");
        tapped("slot.2");
        assert_eq!(places.see(slots, Some(9)).unwrap(), None);
    }
}
