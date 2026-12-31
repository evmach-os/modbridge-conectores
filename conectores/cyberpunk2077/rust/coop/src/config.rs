//! `coop.toml`: o co-op vem desligado.

use std::collections::HashMap;
use std::path::Path;

use mb_cyberpunk_rtti::names::cname;

/// Quem empresta o corpo ao amigo: moradores sem nome nem história, conferidos no jogo, e as aparências vistas
/// em cada um. O jogo não deixa criar um corpo igual ao V.
pub const BODIES: &[(&str, &str, &[&str])] = &[
    (
        "mulher-1",
        "0x1613a5e6f8",
        &[
            "citizen__lowlife_wa_latino_02",
            "citizen__lowlife_wa_latino_04",
            "citizen__lowlife_wa_latino_05",
            "citizen__lowlife_wa_latino_07",
            "citizen__lowlife_wa_latino_08",
            "citizen__lowlife_wa_queen_of_the_stoop_wa_19",
            "queen_of_the_stoop_wa_queen_of_the_stoop_wa_02",
            "queen_of_the_stoop_wa_queen_of_the_stoop_wa_03",
        ],
    ),
    (
        "homem-1",
        "0x15ed58b1f9",
        &[
            "king_of_the_stoop_ma_king_of_the_stoop_ma_01",
            "king_of_the_stoop_ma_king_of_the_stoop_ma_011",
            "king_of_the_stoop_ma_king_of_the_stoop_ma_012",
            "king_of_the_stoop_ma_king_of_the_stoop_ma_013",
            "king_of_the_stoop_ma_king_of_the_stoop_ma_014",
            "king_of_the_stoop_ma_king_of_the_stoop_ma_02",
            "king_of_the_stoop_ma_king_of_the_stoop_ma_03",
            "king_of_the_stoop_ma_king_of_the_stoop_ma_04",
        ],
    ),
    (
        "mulher-2",
        "0x16e94bc745",
        &[
            "citizen__corporat_wa_corporat_wa_09",
            "citizen__corporat_wa_corporat_wa_10",
            "citizen__corporat_wa_corporat_wa_12",
            "citizen__corporat_wa_corporat_wa_13",
            "citizen__corporat_wa_corporat_wa_14",
            "corporat_wa_corporat_wa_03",
            "corporat_wa_corporat_wa_04",
            "corporat_wa_corporat_wa_05",
        ],
    ),
    (
        "homem-2",
        "0x1489add0fd",
        &[
            "citizen__corporat_ma_after_work_01",
            "citizen__corporat_ma_after_work_07",
            "citizen__corporat_ma_after_work_15",
            "citizen__corporat_ma_after_work_18",
            "citizen__corporat_ma_corporat_ma_01",
            "citizen__corporat_ma_corporat_ma_02",
            "citizen__corporat_ma_corporat_ma_05",
            "citizen__corporat_ma_corporat_ma_06",
        ],
    ),
    (
        "mulher-3",
        "0x1535a8826d",
        &[
            "service__vendor_wa_vendor_asian_01",
            "vendors_wa_vendor_wa_01",
            "vendors_wa_vendor_wa_05",
        ],
    ),
    (
        "homem-3",
        "0x15fe503bb5",
        &[
            "citizen__youngster_ma_slacker_ma_03",
            "citizen__youngster_ma_slacker_ma_06",
            "citizen__youngster_ma_slacker_ma_09",
            "citizen__youngster_ma_slacker_ma_11",
            "citizen__youngster_ma_slacker_ma_14",
            "citizen__youngster_ma_slacker_ma_15",
            "citizen__youngster_ma_slacker_ma_16",
            "citizen__youngster_ma_slacker_ma_18",
        ],
    ),
    (
        "homem-4",
        "0x1543f3b947",
        &[
            "citizen__homeless_ma_homeless_ma_03",
            "citizen__homeless_ma_homeless_ma_07",
            "citizen__homeless_ma_homeless_ma_11",
            "citizen__homeless_ma_homeless_ma_13",
            "citizen__homeless_ma_homeless_ma_14",
            "citizen__homeless_ma_homeless_ma_17",
        ],
    ),
];

/// O corpo de um amigo.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Body {
    pub record: String,
    /// A aparência, pelo nome que o jogo dá. `None` = a que o jogo sortear.
    pub look: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Config {
    pub enabled: bool,
    /// Dano e saque divididos. Sem isto, os amigos só se veem.
    pub combat: bool,
    /// O corpo de todos os amigos. `None` = um diferente para cada um.
    pub body: Option<Body>,
    /// O corpo de cada amigo, pelo nome dele na sala.
    pub friends: HashMap<String, Body>,
}

/// Um corpo escolhido: `mulher-1`, `mulher-1:2` (a segunda aparência dela) ou `Character.X:nome_da_aparencia`. Só com a
/// aparência escolhida ela vem preenchida.
fn body(text: &str) -> Result<Body, String> {
    let (name, look) = match text.split_once(':') {
        Some((name, look)) => (name, Some(look)),
        None => (text, None),
    };
    let listed = BODIES.iter().find(|(n, ..)| *n == name);
    let Some((_, record, looks)) = listed else {
        if name.starts_with("Character.") || name.starts_with("0x") {
            let (record, look) = (name.to_string(), look.map(str::to_string));
            return Ok(Body { record, look });
        }
        let names: Vec<_> = BODIES.iter().map(|(n, ..)| *n).collect();
        let names = names.join(", ");
        return Err(format!("não há o corpo {name:?}; escolha entre {names}"));
    };
    let look = look.map(|n| {
        let at = n.parse::<usize>().ok().and_then(|n| n.checked_sub(1));
        let found = at.and_then(|at| looks.get(at));
        found
            .map(|l| (*l).to_string())
            .ok_or_else(|| format!("{name} tem as aparências de 1 a {}", looks.len()))
    });
    Ok(Body {
        record: (*record).to_string(),
        look: look.transpose()?,
    })
}

impl Config {
    /// Sem o arquivo, desligado. Com erro nele, também, e o motivo volta para o log.
    pub fn load(path: &Path) -> (Config, Option<String>) {
        match std::fs::read_to_string(path) {
            Ok(text) => match Config::parse(&text) {
                Ok(c) => (c, None),
                Err(e) => (Config::default(), Some(format!("coop.toml: {e}"))),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Config::default(), None),
            Err(e) => (Config::default(), Some(format!("coop.toml: {e}"))),
        }
    }

    fn parse(text: &str) -> Result<Config, String> {
        let table: toml::Table = text.parse().map_err(|e: toml::de::Error| e.to_string())?;
        let flag = |name: &str| match table.get(name) {
            None => Ok(false),
            Some(v) => v
                .as_bool()
                .ok_or_else(|| format!("{name} deve ser true ou false")),
        };
        let body = |name: &str, v: &toml::Value| match v.as_str() {
            Some(v) => body(v),
            None => Err(format!("o corpo de {name} deve ser um texto")),
        };
        let mut friends = HashMap::new();
        if let Some(all) = table.get("friends") {
            let all = all
                .as_table()
                .ok_or("friends deve ser uma lista de nome = corpo")?;
            for (name, v) in all {
                friends.insert(name.to_lowercase(), body(name, v)?);
            }
        }
        Ok(Config {
            enabled: flag("enabled")?,
            combat: flag("combat")?,
            body: table.get("body").map(|v| body("todos", v)).transpose()?,
            friends,
        })
    }

    /// O corpo de um amigo. Sem escolha em `coop.toml`, sai do nome e do número dele na sala: é o mesmo para todos que o veem, e o
    /// mesmo quando ele renasce.
    pub fn body_of(&self, name: &str, peer: u32) -> Body {
        let name = name.trim().to_lowercase();
        let chosen = self.friends.get(&name).or(self.body.as_ref());
        let mut body = chosen.cloned().unwrap_or_else(|| Body {
            record: BODIES[peer as usize % BODIES.len()].1.into(),
            look: None,
        });
        if body.look.is_none()
            && let Some((.., looks)) = BODIES.iter().find(|(_, r, _)| *r == body.record)
            && !looks.is_empty()
        {
            let at = cname(&name) % looks.len() as u64;
            body.look = Some(looks[at as usize].into());
        }
        body
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vem_desligado_e_erro_tambem_desliga() {
        assert!(!Config::parse("").unwrap().enabled);
        let (c, why) = Config::load(Path::new("nao-existe/coop.toml"));
        assert_eq!((c, why), (Config::default(), None));
        for bad in [
            "enabled = \"sim\"",
            "body = \"Items.money\"",
            "[friends]\nAna = \"ninguem\"",
            "[friends]\nAna = 3",
        ] {
            assert!(Config::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn cada_amigo_tem_o_seu_corpo() {
        let c = Config::parse("enabled = true").unwrap();
        assert!(c.enabled && !c.combat);
        let all: std::collections::HashSet<_> = (1..=7).map(|p| c.body_of("x", p).record).collect();
        assert_eq!(all.len(), BODIES.len().min(7));
        let c = Config::parse("body = \"homem-1\"\n[friends]\nAna = \"Character.x\"").unwrap();
        assert_eq!(c.body_of("ANA", 2).record, "Character.x");
        assert_eq!(c.body_of("Bia", 3).record, BODIES[1].1);
    }

    #[test]
    fn a_roupa_e_sempre_a_mesma_e_a_escolhida_vence() {
        let c = Config::default();
        for (peer, (name, _, looks)) in (0..).zip(BODIES) {
            let one = c.body_of("Bia", peer);
            assert_eq!(one, c.body_of(" bia", peer));
            let look = one.look.expect(name);
            assert!(looks.contains(&look.as_str()));
        }
        let c =
            Config::parse("[friends]\nAna = \"mulher-1:2\"\nBia = \"Character.x:azul\"").unwrap();
        assert_eq!(c.body_of("Ana", 4).look.as_deref(), Some(BODIES[0].2[1]));
        assert_eq!(c.body_of("Bia", 4).look.as_deref(), Some("azul"));
        for bad in ["mulher-1:0", "mulher-1:99", "mulher-1:azul"] {
            assert!(body(bad).is_err(), "{bad}");
        }
    }
}
