//! `mb-archive`: olhar dentro dos pacotes do jogo e montar os nossos.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use clap::{Parser, Subcommand};
use mb_cyberpunk_archive::archive::{self, Archive, unpack};
use mb_cyberpunk_archive::cr2w::{Cr2w, crc32};
use mb_cyberpunk_archive::glb;
use mb_cyberpunk_archive::hash::path_hash;
use mb_cyberpunk_archive::kraken::Kraken;
use mb_cyberpunk_archive::person::{self, Order};
use mb_cyberpunk_archive::value::{self, Class, Value};

/// Uma textura do jogo em BC3 e sem níveis menores, que serve de molde para as nossas.
const TEXTURE: u64 = 0x77F6_E897_7492_DAEE;

/// Um personagem nosso e os corpos do jogo que ganham a aparência dele, `modbridge_<nome>`.
struct Person {
    name: &'static str,
    /// O da expansão e o do jogo base.
    entities: [u64; 2],
    /// Aparência do jogo que serve de molde.
    from: &'static str,
}

const PEOPLE: [Person; 2] = [
    Person {
        name: "iris",
        entities: [0x1DE8_9558_B1E0_8452, 0x0A82_1EDA_392C_3BD0],
        from: "corpo__generic_wa_generic_02",
    },
    Person {
        name: "kael",
        entities: [0xA6FF_1A67_F722_6F18, 0x2385_103E_5522_4B9A],
        from: "corpo__generic_ma_generic_09",
    },
];

#[derive(Parser)]
#[command(about = "Pacotes .archive do Cyberpunk 2077")]
struct Cli {
    /// Pasta do jogo.
    #[arg(long)]
    game: PathBuf,
    /// Um pacote nosso, lido antes dos do jogo.
    #[arg(long)]
    also: Option<PathBuf>,
    #[command(subcommand)]
    what: What,
}

#[derive(Subcommand)]
enum What {
    /// Tira recursos dos pacotes do jogo, com os buffers ao lado.
    Extract {
        out: PathBuf,
        /// Caminhos no jogo (`base\...`) ou números (`0x...`).
        names: Vec<String>,
    },
    /// Mostra as tabelas de um recurso do jogo.
    Info { name: String },
    /// Mostra os campos de um objeto de um recurso do jogo.
    Show { name: String, object: usize },
    /// Monta o pacote de um personagem nosso: `iris` ou `kael`.
    Person {
        who: String,
        model: PathBuf,
        out: PathBuf,
    },
    /// Relê e reescreve recursos do jogo na memória e confere se saem iguais.
    Check {
        #[arg(default_value_t = 200)]
        every: usize,
    },
}

/// Os pacotes do jogo e o da expansão.
fn archives(game: &Path) -> Result<Vec<(PathBuf, Archive)>> {
    let mut all = Vec::new();
    for dir in ["archive/pc/content", "archive/pc/ep1"] {
        let Ok(dir) = std::fs::read_dir(game.join(dir)) else {
            continue;
        };
        for file in dir {
            let path = file?.path();
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            if name.ends_with(".archive") && !name.starts_with("audio") && !name.starts_with("lang")
            {
                all.push((path.clone(), Archive::open(&path)?));
            }
        }
    }
    all.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(all)
}

fn number(name: &str) -> Result<u64> {
    match name.strip_prefix("0x") {
        Some(hex) => Ok(u64::from_str_radix(hex, 16)?),
        None => Ok(path_hash(name)),
    }
}

fn show(file: &Cr2w, class: &Class, deep: usize) {
    for p in &class.fields {
        print!("{:deep$}{} [{}] ", "", p.name, p.kind);
        show_value(file, &p.kind, &p.value, deep + 2);
    }
}

fn show_value(file: &Cr2w, kind: &str, v: &Value, deep: usize) {
    let kind = kind.strip_prefix("array:").unwrap_or(kind);
    match v {
        Value::Plain(_) => {
            let n = v.number().unwrap_or(0);
            match kind {
                "Float" => println!("{}", v.float().unwrap_or(0.0)),
                k if k.contains("Ref:") => {
                    let import = file.imports.get((n as usize).wrapping_sub(1));
                    println!("{}", import.map_or("-", |i| i.path.as_str()));
                }
                "CName" => println!("{}", file.name_of(n as u16)),
                k if k.starts_with(['E', 'e'])
                    || k.contains("PackingE")
                    || k.contains("Packinge") =>
                {
                    println!("{}", file.name_of(n as u16));
                }
                _ => println!("{n}"),
            }
        }
        Value::Raw(b) => println!("? {} bytes {:02x?}", b.len(), &b[..b.len().min(24)]),
        Value::Class(c) => {
            println!();
            show(file, c, deep);
        }
        Value::List(all) => {
            println!("({})", all.len());
            for v in all.iter().take(120) {
                print!("{:deep$}- ", "");
                show_value(file, kind, v, deep + 2);
            }
        }
    }
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let kraken = Kraken::load(&cli.game)?;
    let mut all = archives(&cli.game)?;
    if let Some(path) = cli.also {
        all.insert(0, (path.clone(), Archive::open(&path)?));
    }
    let read = |name: &str| {
        let hash = number(name)?;
        let found = all.iter().find(|(_, a)| a.find(hash).is_some());
        let (path, a) = found.with_context(|| format!("{name}: não está no jogo"))?;
        Ok::<_, anyhow::Error>((path, a.read(hash, Some(&kraken))?))
    };
    match cli.what {
        What::Extract { out, names } => {
            std::fs::create_dir_all(&out)?;
            for name in names {
                let (_, r) = read(&name)?;
                let file = out.join(name.rsplit(['\\', '/']).next().unwrap_or(&name));
                std::fs::write(&file, &r.main)?;
                for (i, (stored, size)) in r.buffers.iter().enumerate() {
                    std::fs::write(
                        format!("{}.{i}.buffer", file.display()),
                        unpack(stored.clone(), *size, Some(&kraken))?,
                    )?;
                }
                println!(
                    "{} ({} + {} buffers)",
                    file.display(),
                    r.main.len(),
                    r.buffers.len()
                );
            }
        }
        What::Info { name } => {
            let (path, r) = read(&name)?;
            let c = Cr2w::read(&r.main)?;
            println!("{} versão {} build {}", path.display(), c.version, c.build);
            for i in &c.imports {
                println!("usa {} [{}] {}", i.path, c.name_of(i.class), i.flags);
            }
            for (i, o) in c.objects.iter().enumerate() {
                println!(
                    "objeto {i} {} pai {} {} bytes",
                    c.name_of(o.class),
                    o.parent,
                    o.data.len()
                );
            }
            for (b, (stored, _)) in c.buffers.iter().zip(&r.buffers) {
                let sum = if crc32(stored) == b.crc {
                    "confere"
                } else {
                    "não confere"
                };
                println!("buffer guardado {} aberto {} soma {sum}", b.stored, b.size);
            }
        }
        What::Show { name, object } => {
            let c = Cr2w::read(&read(&name)?.1.main)?;
            show(&c, &value::read(&c, object)?, 0);
        }
        What::Person { who, model, out } => {
            let person = PEOPLE.iter().find(|p| p.name == who);
            let person = person.with_context(|| format!("{who}: personagem desconhecido"))?;
            let mut model = glb::read(&std::fs::read(model)?)?;
            let open = |hash: u64| {
                let (_, mut r) = read(&format!("0x{hash:x}"))?;
                for (bytes, size) in &mut r.buffers {
                    *bytes = unpack(std::mem::take(bytes), *size, Some(&kraken))?;
                }
                Ok(r)
            };
            // sem a expansão, o corpo dela não existe
            let entities: Vec<u64> = (person.entities.into_iter())
                .filter(|e| read(&format!("0x{e:x}")).is_ok())
                .collect();
            let order = Order {
                entities: &entities,
                from: person.from,
                name: &format!("modbridge_{who}"),
                texture: TEXTURE,
                flip_v: false,
            };
            let all = person::build(&open, &order, &mut model)?;
            archive::write(&out, &all)?;
            let back = Archive::open(&out)?;
            for (hash, r) in &all {
                ensure!(
                    back.read(*hash, None)? == *r,
                    "0x{hash:016x} não voltou igual do pacote"
                );
            }
            println!("{}: {} recursos", out.display(), all.len());
        }
        What::Check { every } => {
            let (mut same, mut other, mut raw) = (0, Vec::new(), 0);
            let (mut opened, mut closed) = (0, 0);
            for (path, a) in &all {
                for e in a.entries.iter().step_by(every.max(1)) {
                    let bytes = a
                        .main(e, Some(&kraken))
                        .with_context(|| format!("{} {:016x}", path.display(), e.hash))?;
                    if !bytes.starts_with(b"CR2W") {
                        raw += 1;
                        continue;
                    }
                    let mut c = Cr2w::read(&bytes)?;
                    for i in 0..c.objects.len() {
                        let was = c.objects[i].data.clone();
                        let Ok(class) = value::read(&c, i) else {
                            closed += 1;
                            continue;
                        };
                        value::write(&mut c, i, &class)?;
                        if c.objects[i].data == was {
                            opened += 1
                        } else {
                            closed += 1
                        }
                    }
                    if Cr2w::read(&bytes)?.write()? == bytes {
                        same += 1;
                    } else {
                        let wrote = Cr2w::read(&bytes)?.write()?;
                        let first = wrote
                            .iter()
                            .zip(&bytes)
                            .enumerate()
                            .position(|(i, (a, b))| a != b && !(32..36).contains(&i));
                        other.push((e.hash, first, wrote.len(), bytes.len()));
                    }
                }
            }
            println!("objetos: {opened} reescritos iguais, {closed} não");
            println!("iguais {same}, diferentes {}, sem CR2W {raw}", other.len());
            for (hash, first, wrote, real) in other.iter().take(5) {
                println!("0x{hash:016x} no byte {first:?}, {wrote} de {real}");
            }
            if same == 0 {
                bail!("nenhum recurso conferido");
            }
        }
    }
    Ok(())
}
