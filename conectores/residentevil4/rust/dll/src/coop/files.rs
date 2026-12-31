//! Os arquivos do jogo de que os corpos dos amigos precisam, lidos pelo próprio jogo para uma memória nossa. Nunca espera: cada passo é
//! um quadro. Uma vez lidos, ficam até o jogo fechar.

use std::time::{Duration, Instant};

use mb_loader::memory::{Memory, ProcessMemory, module_base};

use super::call;

/// Um arquivo da lista do jogo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum File {
    /// Leon: os modelos e os movimentos dele.
    Leon,
    /// Os dois policiais do começo da história.
    Police,
    /// A pistola: o modelo, e como se anda e se mira com ela.
    Handgun,
    /// O arquivo dos policiais traz as cabeças, mas não a pintura delas: essa está nos pacotes da cena do carro. Este é feito aqui.
    Faces,
}

impl File {
    pub const ALL: [Self; 4] = [Self::Leon, Self::Police, Self::Handgun, Self::Faces];

    /// O lugar na lista do jogo, que é também o das texturas.
    const fn index(self) -> u32 {
        match self {
            Self::Leon => 0x06,
            Self::Police => 0x4D,
            Self::Handgun => 0x09,
            Self::Faces => u32::MAX,
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Leon => "em/pl00.das",
            Self::Police => "em/pl07.das",
            Self::Handgun => "em/wep02.das",
            Self::Faces => "os rostos dos policiais",
        }
    }
}

/// Cabe o maior deles, com folga.
const ROOM: usize = 2 << 20;
const PATIENCE_S: u64 = 15;
/// Perguntar pelas texturas logo depois de pedir responde "prontas" para as que ainda nem entraram na fila.
const SETTLE_MS: u128 = 250;
const ALREADY: Duration = Duration::from_secs(1);

enum Step {
    Waiting,
    Reading(u32, Instant),
    Painting(Instant),
    Ready,
    Failed,
}

struct Loaded {
    file: File,
    step: Step,
    /// Alinhado, e nunca devolvido: o jogo pode ainda estar escrevendo ou desenhando.
    data: &'static mut [u32],
}

#[derive(Default)]
pub struct Files(Vec<Loaded>, Option<Instant>);

impl Files {
    /// Um passo. Verdadeiro quando está tudo pronto.
    pub fn step(&mut self) -> Result<bool, String> {
        if self.0.is_empty() {
            for file in File::ALL {
                self.0.push(Loaded {
                    file,
                    step: Step::Waiting,
                    data: Box::leak(vec![0u32; ROOM / 4].into_boxed_slice()),
                });
            }
        }
        for one in &mut self.0 {
            match one.step {
                Step::Ready => continue,
                Step::Failed => return Err(format!("o jogo não leu {}", one.file.name())),
                _ => one.advance(),
            }
            // Um por vez.
            return Ok(false);
        }
        Ok(true)
    }

    /// Uma cena que usa os mesmos rostos solta a pintura deles quando acaba: aí ela é pedida de novo.
    pub fn keep(&mut self) {
        if self.1.is_some_and(|last| last.elapsed() < ALREADY) {
            return;
        }
        self.1 = Some(Instant::now());
        for one in &mut self.0 {
            let done = matches!(one.step, Step::Ready) && one.file == File::Faces;
            if done && !(painted(YOUNG) && painted(BEARDED)) {
                one.step = Step::Waiting;
            }
            if one.file == File::Faces && !matches!(one.step, Step::Ready) {
                one.advance();
            }
        }
    }

    /// O endereço de uma parte do arquivo. `slot` é o lugar dela no índice do começo.
    pub fn part(&self, file: File, slot: u32) -> Option<u32> {
        let one = self.0.iter().find(|l| l.file == file)?;
        matches!(one.step, Step::Ready | Step::Painting(_)).then_some(())?;
        let far = *one.data.get(slot as usize / 4)?;
        let start = one.data.as_ptr() as usize as u32;
        ((far as usize) < ROOM && far != 0).then(|| start + far)
    }

    /// Se um endereço é de um dos nossos arquivos.
    pub fn owns(&self, at: u32) -> bool {
        self.0.iter().any(|l| {
            let start = l.data.as_ptr() as usize as u32;
            (start..start + ROOM as u32).contains(&at)
        })
    }
}

impl Loaded {
    fn advance(&mut self) {
        let base = module_base();
        if self.file == File::Faces {
            return self.paint_faces();
        }
        self.step = match self.step {
            Step::Waiting => {
                let entry = base + call::FILES + u64::from(self.file.index()) * 8;
                let name = ProcessMemory.u32(entry).unwrap_or_default();
                let known = self.file.name().as_bytes();
                if ProcessMemory.block(name.into(), known.len()).as_deref() != Some(known) {
                    return self.step = Step::Failed;
                }
                // SAFETY: conferida em `start`. O destino vive para sempre e cabe o maior dos arquivos da lista.
                let ticket = unsafe {
                    call::function::<call::Load>(call::LOAD)(
                        name,
                        self.data.as_mut_ptr(),
                        0,
                        0,
                        0,
                        0x8100,
                        c"modbridge".as_ptr().cast(),
                        1,
                    )
                };
                if ticket < 0 {
                    Step::Failed
                } else {
                    Step::Reading(ticket as u32, Instant::now())
                }
            }
            Step::Reading(ticket, since) => {
                let mut about = [0u32; 0x210 / 4];
                // SAFETY: conferida em `start`; escreve 0x208 bytes.
                let done = unsafe {
                    call::function::<call::Poll>(call::POLL)(
                        (base + call::READER) as u32,
                        ticket,
                        about.as_mut_ptr(),
                    )
                };
                match done {
                    1 => {
                        if self.file == File::Handgun {
                            still_faces(self.data);
                            into_hand(self.data);
                        }
                        // SAFETY: conferida em `start`; só põe o pedido na fila do vídeo.
                        unsafe {
                            call::function::<call::Paint>(call::PAINT)(self.file.index(), 0);
                        }
                        Step::Painting(Instant::now())
                    }
                    d if d < 0 || since.elapsed().as_secs() > PATIENCE_S => Step::Failed,
                    _ => return,
                }
            }
            Step::Painting(since) => {
                // SAFETY: conferida em `start`; só pergunta.
                let ready =
                    || unsafe { call::function::<call::Painted>(call::PAINTED)(self.file.index()) };
                if since.elapsed().as_millis() >= SETTLE_MS && ready() {
                    Step::Ready
                } else if self.file == File::Handgun && since.elapsed() > ALREADY {
                    // Já estavam na memória, com a arma de quem joga: o jogo não avisa de novo.
                    Step::Ready
                } else if since.elapsed().as_secs() > PATIENCE_S {
                    Step::Failed
                } else {
                    return;
                }
            }
            Step::Ready | Step::Failed => return,
        };
    }

    fn paint_faces(&mut self) {
        self.step = match self.step {
            Step::Waiting => {
                let bytes = faces();
                let words = bytes.as_chunks::<4>().0.iter();
                for (to, from) in self.data.iter_mut().zip(words) {
                    *to = u32::from_le_bytes(*from);
                }
                for pack in [YOUNG, BEARDED] {
                    // SAFETY: conferida em `check`; só põe o pedido na fila do vídeo.
                    unsafe { call::function::<call::Pack>(call::PACK)(pack, 0) };
                }
                Step::Painting(Instant::now())
            }
            Step::Painting(_) if painted(YOUNG) && painted(BEARDED) => Step::Ready,
            Step::Painting(since) if since.elapsed().as_secs() > PATIENCE_S => Step::Failed,
            _ => return,
        };
    }
}

/// As duas cenas de onde vêm os rostos.
const YOUNG: u32 = 0x0D10_0410;
const BEARDED: u32 = 0x0D10_0440;

fn painted(pack: u32) -> bool {
    let start = module_base() + call::PACKS;
    (0..call::PACK_COUNT).any(|i| {
        let one = start + i * call::PACK_SIZE;
        ProcessMemory.u32(one + call::PACK_ID) == Some(pack)
            && ProcessMemory.u8(one + call::PACK_READY) == Some(1)
    })
}

/// O lado de cada textura, o que ela é (14 = a pintura, 0 = o recorte, 3 = o relevo) e o número dela no pacote, na ordem em que a cabeça
/// as usa.
type Paints = &'static [(u16, u32, u32)];
/// A cabeça do motorista: as lentes e o recorte delas, a armação e o relevo, os cílios e o recorte, e o rosto.
const YOUNG_PAINTS: Paints = &[
    (32, 14, 6),
    (32, 0, 7),
    (32, 14, 8),
    (16, 3, 9),
    (64, 14, 11),
    (64, 0, 12),
    (512, 14, 10),
];
/// A do outro: os cílios, o recorte deles e o rosto.
const BEARDED_PAINTS: Paints = &[(64, 14, 1), (64, 0, 2), (512, 14, 0)];

/// Um arquivo com as duas listas de texturas, nos lugares 0x10 e 0x14 do índice.
fn faces() -> Vec<u8> {
    let start = 0x20;
    let first = paints(YOUNG, YOUNG_PAINTS);
    let second = start + first.len() as u32;
    let index = [2, 0, 0, 0, start, second, 0, 0];
    let mut all: Vec<u8> = index.iter().flat_map(|v: &u32| v.to_le_bytes()).collect();
    all.extend(first);
    all.extend(paints(BEARDED, BEARDED_PAINTS));
    all
}

/// Uma lista de texturas no formato do jogo: o índice, um cabeçalho para cada e o pacote com o número.
fn paints(pack: u32, all: Paints) -> Vec<u8> {
    const HEAD: u32 = 0x24;
    let count = all.len() as u32;
    let heads = 12 + 8 * count;
    let ends = heads + HEAD * count;
    let mut words = vec![0x7856_3412, count, 12];
    words.extend((0..count).flat_map(|i| [heads + HEAD * i, 0]));
    for (i, (side, format, _)) in (0..).zip(all) {
        let side = u32::from(*side);
        words.extend([side | side << 16, *format, ends + 8 * i, 1, 1, 1, 1, 0, 0]);
    }
    words.extend(all.iter().flat_map(|(_, _, id)| [pack, *id]));
    // Alinhado como o jogo guarda os dele.
    words.resize(words.len().next_multiple_of(8), 0);
    words.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// A pistola, no índice do arquivo dela, e o osso da mão direita, com o lugar dele no corpo parado.
const PISTOL: usize = 0x18;
const HAND: u8 = 10;
const HAND_AT: [f32; 3] = [-704.0, 1507.8, -34.4];

/// O modelo da pistola tem os próprios ossos: aqui ele passa a ser uma peça do corpo, presa na mão.
fn into_hand(data: &mut [u32]) {
    let Some(model) = data.get(PISTOL / 4).map(|n| *n as usize / 4) else {
        return;
    };
    let Some(model) = data.get_mut(model..).filter(|m| m.len() > 24) else {
        return;
    };
    // No modelo: os ossos, os pesos, quantos são, os pontos e quantos são.
    let [bones, weights, counts, points] = [0, 5, 6, 12].map(|i| model[i] as usize);
    let count = (model[14] & 0xFFFF) as usize;
    let [weight_count, bone_count, ..] = counts.to_le_bytes().map(usize::from);
    let hand = u32::from(HAND);
    for i in 0..bone_count {
        let start = bones / 4 + i * 4;
        if let Some(bone) = model.get_mut(start..start + 4) {
            // O osso, sem outro acima dele, e onde ele fica no corpo parado.
            let [x, y, z] = HAND_AT.map(f32::to_bits);
            bone.copy_from_slice(&[0xFF00 | hand, x, y, z]);
        }
    }
    for i in 0..weight_count {
        if let Some(weight) = model.get_mut(weights / 4 + i * 2) {
            // Três ossos e quantos valem; depois vem quanto vale cada um.
            *weight = *weight & 0xFF00_0000 | hand;
        }
    }
    let points = model.iter_mut().skip(points / 4).take(count * 3);
    for (value, by) in points.zip(HAND_AT.iter().cycle()) {
        *value = (f32::from_bits(*value) + by).to_bits();
    }
}

/// Um osso sem peso em modelo nenhum.
const SPARE: u8 = 29;
/// Os da cabeça para cima. Em Leon alguns levam a arma; nos policiais são do rosto.
const FACE: std::ops::Range<u8> = 26..34;

/// Os movimentos com a pistola não mexem no rosto de quem não é Leon.
fn still_faces(data: &mut [u32]) {
    let count = data.first().map_or(0, |n| *n as usize).min(256);
    let index: Vec<_> = data.iter().skip(4).take(count * 2).copied().collect();
    let (starts, kinds) = index.split_at(index.len().min(count));
    // SAFETY: os mesmos bytes, vistos um a um.
    let bytes = unsafe {
        std::slice::from_raw_parts_mut(data.as_mut_ptr().cast::<u8>(), size_of_val(data))
    };
    for (start, _) in (starts.iter().zip(kinds)).filter(|(_, k)| k.to_le_bytes() == *b"FCV\0") {
        // Os quadros, quantos canais, o tipo de cada um e o osso de cada um.
        let start = *start as usize;
        let channels = bytes.get(start + 2).map_or(0, |n| usize::from(*n));
        let bones = start + 3 + 2 * channels;
        for bone in bytes.get_mut(bones..bones + channels).unwrap_or_default() {
            if FACE.contains(bone) {
                *bone = SPARE;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_paints_are_a_list_the_game_reads() {
        let all = paints(BEARDED, BEARDED_PAINTS);
        let at = |i: usize| u32::from_le_bytes(all[i..i + 4].try_into().unwrap());
        assert_eq!([at(0), at(4), at(12)], [0x7856_3412, 3, 0x24]);
        // O terceiro: o rosto, a primeira do pacote.
        let head = at(12 + 16) as usize;
        assert_eq!([at(head), at(head + 4)], [512 << 16 | 512, 14]);
        let end = at(head + 8) as usize;
        assert_eq!([at(end), at(end + 4)], [BEARDED, 0]);
        let file = faces();
        let second = u32::from_le_bytes(file[0x14..0x18].try_into().unwrap()) as usize;
        assert_eq!(file[second..], all[..]);
    }

    #[test]
    fn the_pistol_goes_to_the_hand() {
        let mut data = vec![0; 60];
        data[PISTOL / 4] = 40;
        let model = &mut data[10..];
        model[0] = 100;
        model[5] = 116;
        model[6] = u32::from_le_bytes([2, 1, 0, 0]);
        model[12] = 132;
        model[14] = 1;
        model[25] = 0x0001;
        model[29] = u32::from_le_bytes([3, 0, 0, 1]);
        model[30] = 100;
        model[31] = u32::from_le_bytes([2, 0, 0, 1]);
        model[33] = 4f32.to_bits();
        into_hand(&mut data);
        let model = &data[10..];
        assert_eq!(model[25], 0xFF00 | 10);
        assert_eq!(f32::from_bits(model[26]), -704.0);
        for weight in [29, 31] {
            assert_eq!(model[weight].to_le_bytes(), [HAND, 0, 0, 1]);
        }
        assert_eq!(model[30], 100);
        assert_eq!(f32::from_bits(model[33]), -700.0);
        assert_eq!(f32::from_bits(model[35]), -34.4);
        into_hand(&mut []);
    }

    #[test]
    fn the_face_stays_still_and_the_rest_moves() {
        // Um arquivo com um movimento de três canais, começando no byte 24.
        let mut data = vec![1, 0, 0, 0, 24, u32::from_le_bytes(*b"FCV\0"), 0, 0, 0];
        data[6] = u32::from_le_bytes([10, 0, 3, 1]);
        data[7] = u32::from_le_bytes([0, 2, 0, 2]);
        data[8] = u32::from_le_bytes([0, 25, 32, 40]);
        still_faces(&mut data);
        assert_eq!(data[8].to_le_bytes(), [0, 25, SPARE, 40]);
        still_faces(&mut []);
        still_faces(&mut [u32::MAX, 9]);
    }
}
