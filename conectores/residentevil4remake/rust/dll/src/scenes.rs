//! As cenas do jogo: em volta da pessoa, nos dois olhos, ou numa tela parada, como no cinema.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::*};

use mb_loader::choices;
use mb_loader::filelog::FileLog;

/// A escolha na tela Jogar: `scenes = "3d"` (o padrão) ou `"screen"`.
const KEY: &str = "scenes";
static AROUND: AtomicBool = AtomicBool::new(true);

/// `dir`: a pasta do `vr.toml`.
pub fn start(dir: &Path, log: &FileLog) {
    let around = is_around(choices::read(dir, KEY).as_deref());
    AROUND.store(around, Relaxed);
    log.line(match around {
        true => "cenas: em volta da pessoa",
        false => "cenas: na tela parada",
    });
}

fn is_around(choice: Option<&str>) -> bool {
    choice != Some("screen")
}

/// As cenas ficam em volta da pessoa?
pub fn around() -> bool {
    AROUND.load(Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scenes_are_around_unless_the_person_says_otherwise() {
        assert!(is_around(None) && is_around(Some("3d")) && is_around(Some("?")));
        assert!(!is_around(Some("screen")));
    }
}
