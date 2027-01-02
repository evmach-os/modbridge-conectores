//! O modo de tela e a resolução que o jogo lê ao abrir. Com "Cheia, sem bordas", ele abre em janela, na resolução do monitor ou na que o
//! DLSS vai ampliar até ela. O que a pessoa tinha escolhido fica guardado, e volta quando ela desliga a opção.
//!
//! Só mexemos no arquivo da nossa pasta de saves, nunca no do jogo sem o mod.

use std::fs;
use std::io;
use std::path::Path;

use mb_d3d11::{full, service};
use mb_loader::filelog::FileLog;
use mb_loader::memory::{Memory, ProcessMemory, module_base};
use mb_vr_d3d12::config::VrConfig;

const FILE: &str = "GraphicsConfig.xml";
/// Na pasta de dados: as escolhas de antes, no mesmo formato.
const BEFORE: &str = "tela-de-antes.xml";
/// De quando a suavização saía por este arquivo. Agora ela sai na hora (`smooth.rs`), e a da pessoa volta para cá.
const SMOOTH_BEFORE: &str = "suavizacao-de-antes.xml";

/// Os tamanhos que o jogo oferece, da tabela dele.
const SIZES: [[u32; 2]; 12] = [
    [800, 450],
    [1024, 576],
    [1152, 648],
    [1280, 720],
    [1440, 810],
    [1600, 900],
    [1680, 945],
    [1920, 1080],
    [2048, 1152],
    [2560, 1440],
    [3200, 1800],
    [3840, 2160],
];

/// Com o VR ligado ao abrir: cada olho vê só um pedaço da imagem, e a nitidez do headset pede a maior. Na segunda, "Nitidez" do menu está
/// na do monitor.
const IN_VR: [[u32; 2]; 2] = [[3840, 2160], [2560, 1440]];

/// Em janela, o jogo só aceita os tamanhos que cabem no monitor. São as duas comparações dele, largura e altura, e os saltos de cada uma
/// (`docs/MARCAS.md`).
const FITS: u64 = 0xEF_9414;
const FITS_CODE: [u8; 10] = [0x39, 0x77, 0xFC, 0x7F, 0x23, 0x44, 0x39, 0x3F, 0x7F, 0x1E];
const ANY_CODE: [u8; 10] = [0x39, 0x77, 0xFC, 0x90, 0x90, 0x44, 0x39, 0x3F, 0x90, 0x90];

const MODE: &str = "ScreenMode";
const WIDTH: &str = "Resolution-WindowScreenWidth";
const HEIGHT: &str = "Resolution-WindowScreenHeight";
const SMOOTH: &str = "Antialiasing";
/// Sem isto, o jogo volta ao pacote pronto de opções.
const QUALITY: &str = "QualitySetting";

type Change<'a> = (&'a str, &'a str);

/// O arquivo que o jogo cria na primeira vez.
const FIRST: &str = "<?xml version=\"1.0\" encoding=\"UTF-16\" ?>\r
<config><ScreenMode>FULLSCREEN</ScreenMode>\r
<Resolution-WindowScreenWidth>1920</Resolution-WindowScreenWidth>\r
<Resolution-WindowScreenHeight>1080</Resolution-WindowScreenHeight>\r
<Resolution-FullScreenWidth>1920</Resolution-FullScreenWidth>\r
<Resolution-FullScreenHeight>1080</Resolution-FullScreenHeight>\r
<Auto-detectBestRenderingSettings>ON</Auto-detectBestRenderingSettings>\r
<QualitySetting>HIGH</QualitySetting>\r
<TextureQuality>HIGH</TextureQuality>\r
<Antialiasing>ON</Antialiasing>\r
<SSAO>HIGH</SSAO>\r
<DepthOfField>HIGH</DepthOfField>\r
<MotionBlur>HIGH</MotionBlur>\r
<ShadowQuality>HIGH</ShadowQuality>\r
<LightingQuality>HIGH</LightingQuality>\r
<EffectsQuality>HIGH</EffectsQuality>\r
<ReflectionQuality>HIGH</ReflectionQuality>\r
<WaterSurfaceQuality>HIGH</WaterSurfaceQuality>\r
<ShadeQuality>HIGH</ShadeQuality>\r
</config>\r
";

/// Chame antes de o jogo ler o arquivo. `saves`: a nossa pasta; `dir`: a de dados deste jogo; `folders`: onde está o DLSS.
pub fn prepare(saves: &Path, dir: &Path, folders: &[std::path::PathBuf], log: &FileLog) {
    let choice = service::chosen(dir);
    let mode = service::expected(dir, folders);
    let file = saves.join(FILE);
    let smooth = [(QUALITY, "CUSTOM"), (SMOOTH, "OFF")];
    match put(&file, &dir.join(SMOOTH_BEFORE), smooth, false) {
        Ok(true) => log.line("a suavização do jogo voltou a ser a de antes"),
        Ok(false) => {}
        Err(e) => log.line(format!("a suavização do jogo fica como está: {e}")),
    }
    let in_vr = service::expected_in_vr(dir, folders);
    let text = fs::read_to_string(dir.join("vr.toml")).unwrap_or_default();
    let mut size = for_eyes(&text, in_vr);
    full::for_headset(eyes(&text));
    if size.is_some() {
        full::claim_larger();
        if let Err(e) = accept_any() {
            log.line(format!("no headset, a nitidez fica na do monitor: {e}"));
        }
    } else if choice.fill {
        full::claim();
        size = full::main_screen().and_then(|s| full::image_for(s, mode, &SIZES));
        if size.is_none() {
            log.line("não sei a resolução do monitor: a do jogo fica como está");
            return;
        }
    }
    match screen(&file, &dir.join(BEFORE), size) {
        Ok(true) => log.line(match size {
            Some([w, h]) => format!("vídeo do jogo: {w}x{h}, em janela"),
            None => "vídeo do jogo: como era antes".into(),
        }),
        Ok(false) => {}
        Err(e) => log.line(format!("a resolução do jogo fica como está: {e}")),
    }
}

/// Deixa o jogo usar um tamanho maior que o monitor. Só nesta vez em que ele está aberto: nada muda no disco.
fn accept_any() -> Result<(), String> {
    let at = module_base() + FITS;
    if ProcessMemory.array(at) != Some(FITS_CODE) {
        return Err("esta versão do jogo é outra".into());
    }
    // O jogo ainda não passou por ali: ele só lê a resolução depois.
    let done = ProcessMemory.write(at, &ANY_CODE);
    done.then_some(()).ok_or_else(|| "o Windows recusou".into())
}

/// O tamanho da imagem que vai ao headset.
fn eyes(config: &str) -> [u32; 2] {
    let sharp = VrConfig::parse(config).map_or(true, |(c, _)| c.stereo.sharp);
    IN_VR[usize::from(!sharp)]
}

/// Em que tamanho o jogo desenha, se abre com o VR ligado: com o DLSS, menor, e ele amplia até o do headset.
fn for_eyes(config: &str, mode: Option<mb_dlss::Mode>) -> Option<[u32; 2]> {
    let (c, _) = VrConfig::parse(config).ok()?;
    let size = eyes(config);
    c.enabled
        .then(|| full::image_for(size, mode, &SIZES).unwrap_or(size))
}

/// `size` = em janela, neste tamanho; `None` = como a pessoa tinha deixado.
fn screen(file: &Path, before: &Path, size: Option<[u32; 2]>) -> io::Result<bool> {
    let [w, h] = size.unwrap_or_default().map(|v| v.to_string());
    let all = [(MODE, "WINDOW"), (WIDTH, &*w), (HEIGHT, &*h)];
    put(file, before, all, size.is_some())
}

/// Com `on`, estas opções ficam assim, e as da pessoa ficam guardadas em `before`; sem ele, voltam. Falso = não havia o que fazer.
fn put<const N: usize>(file: &Path, before: &Path, all: [Change; N], on: bool) -> io::Result<bool> {
    let old = read(before)?;
    let now = read(file)?;
    if !on {
        let (Some(old), Some(now)) = (old, now) else {
            return Ok(false);
        };
        let mut new = now;
        for (tag, _) in all {
            new = with(&new, tag, value(&old, tag)?)?;
        }
        write(file, &new)?;
        fs::remove_file(before)?;
        return Ok(true);
    }
    let now = now.unwrap_or_else(|| FIRST.into());
    let mut new = now.clone();
    for (tag, value) in all {
        new = with(&new, tag, value)?;
    }
    if old.is_none() {
        write(before, &now)?;
    }
    if new != now || !file.exists() {
        write(file, &new)?;
    }
    Ok(true)
}

fn strange(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.to_owned())
}

/// Onde está o valor de `tag`.
fn spot(text: &str, tag: &str) -> io::Result<std::ops::Range<usize>> {
    let open = format!("<{tag}>");
    let from = text.find(&open).map(|i| i + open.len());
    let from = from.ok_or_else(|| strange(&format!("não achei {tag} em {FILE}")))?;
    let len = (text[from..].find("</")).ok_or_else(|| strange("arquivo de vídeo cortado"))?;
    Ok(from..from + len)
}

fn value<'a>(text: &'a str, tag: &str) -> io::Result<&'a str> {
    Ok(&text[spot(text, tag)?])
}

fn with(text: &str, tag: &str, value: &str) -> io::Result<String> {
    let mut new = text.to_owned();
    new.replace_range(spot(text, tag)?, value);
    Ok(new)
}

/// `None` = não existe. O jogo grava em UTF-16, sem a marca do começo; ela é mantida se houver.
fn read(file: &Path) -> io::Result<Option<String>> {
    let bytes = match fs::read(file) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        bytes => bytes?,
    };
    let (units, rest) = bytes.as_chunks::<2>();
    let units: Vec<u16> = units.iter().map(|u| u16::from_le_bytes(*u)).collect();
    let text = String::from_utf16(&units).ok().filter(|_| rest.is_empty());
    text.map(Some)
        .ok_or_else(|| strange("arquivo de vídeo ilegível"))
}

fn write(file: &Path, text: &str) -> io::Result<()> {
    let bytes: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let half = file.with_extension("modbridge");
    fs::write(&half, bytes)?;
    fs::rename(half, file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_headset_asks_for_a_larger_image() {
        let on = "enabled = true\n";
        assert_eq!(for_eyes("", None), None);
        assert_eq!(for_eyes(on, None), Some([3840, 2160]));
        let with = |mode| for_eyes(on, Some(mode));
        assert_eq!(with(mb_dlss::Mode::Dlaa), Some([3840, 2160]));
        assert_eq!(with(mb_dlss::Mode::Quality), Some([2560, 1440]));
        assert_eq!(with(mb_dlss::Mode::Performance), Some([1920, 1080]));
        assert!(IN_VR.iter().all(|s| SIZES.contains(s)));
    }

    #[test]
    fn the_choice_of_the_player_comes_back() {
        let dir = std::env::temp_dir().join(format!("mb-ds3-video-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let (file, before) = (dir.join(FILE), dir.join(BEFORE));
        let theirs = with(FIRST, "ShadowQuality", "LOW").unwrap();
        write(&file, &theirs).unwrap();
        // Desligado desde sempre: nada muda.
        assert!(!screen(&file, &before, None).unwrap());
        screen(&file, &before, Some([2560, 1440])).unwrap();
        let now = read(&file).unwrap().unwrap();
        let all = [MODE, WIDTH, HEIGHT].map(|t| value(&now, t).unwrap());
        assert_eq!(all, ["WINDOW", "2560", "1440"]);
        assert_eq!(value(&now, "ShadowQuality").unwrap(), "LOW");
        // Outro modo do DLSS: o guardado continua sendo o da pessoa. O que ela mudou depois, fora da tela, fica.
        screen(&file, &before, Some([1680, 945])).unwrap();
        let now = read(&file).unwrap().unwrap();
        write(&file, &with(&now, "SSAO", "OFF").unwrap()).unwrap();
        screen(&file, &before, None).unwrap();
        let back = read(&file).unwrap().unwrap();
        assert_eq!(back, with(&theirs, "SSAO", "OFF").unwrap());
        assert!(!before.exists());
        // A suavização tem a própria guarda, e as duas não se atrapalham.
        let (soft, smooth) = (
            dir.join(SMOOTH_BEFORE),
            [(QUALITY, "CUSTOM"), (SMOOTH, "OFF")],
        );
        put(&file, &soft, smooth, true).unwrap();
        screen(&file, &before, Some([2560, 1440])).unwrap();
        let now = read(&file).unwrap().unwrap();
        assert_eq!(
            [SMOOTH, MODE].map(|t| value(&now, t).unwrap()),
            ["OFF", "WINDOW"]
        );
        put(&file, &soft, smooth, false).unwrap();
        screen(&file, &before, None).unwrap();
        assert_eq!(read(&file).unwrap().unwrap(), back);
        // Na primeira vez ainda não há arquivo; um que não conhecemos fica como está.
        fs::remove_file(&file).unwrap();
        screen(&file, &before, Some([1280, 720])).unwrap();
        assert_eq!(
            value(&read(&file).unwrap().unwrap(), WIDTH).unwrap(),
            "1280"
        );
        write(&file, "<config></config>").unwrap();
        assert!(screen(&file, &before, Some([1280, 720])).is_err());
        assert_eq!(read(&file).unwrap().unwrap(), "<config></config>");
        fs::remove_dir_all(dir).unwrap();
    }
}
