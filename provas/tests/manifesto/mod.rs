//! O que o conector do Dark Souls III diz que o jogo sabe fazer, lido do manifesto dele.

use std::sync::LazyLock;

pub static CAPABILITIES: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    let text = include_str!("../../../conectores/darksouls3/manifest.json");
    let json: serde_json::Value = serde_json::from_str(text).expect("JSON");
    let names = json["supports"]["abilities"].as_array().expect("lista");
    (names.iter().map(|n| n.as_str().expect("texto")))
        .map(|n| &*n.to_string().leak())
        .collect()
});
