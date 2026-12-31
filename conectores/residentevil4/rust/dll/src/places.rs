//! Onde cada coisa está no `bio4.exe` 1.1.0, a partir do começo dele na memória.

/// Onde o jogo guarda o objeto da nuvem da Steam.
pub const CLOUD: u64 = 0x00E2_2358;
/// Onde o jogo guarda o vídeo dele (`IDirect3DDevice9`).
pub const DEVICE: u64 = 0x00CE_CB28;

/// Leon, ou quem a pessoa controla: um ponteiro.
pub const PLAYER: u64 = 0x0085_7054;
/// O estado geral da partida: um ponteiro.
pub const GAME: u64 = 0x0080_6F3C;
/// O controle da câmera: o próprio objeto.
pub const CAMERA: u64 = 0x0087_02D0;

/// A suavização da câmera: com o primeiro bit ligado, o quadro mostra a câmera como ela está.
pub const SMOOTHING_CUT: u64 = 0x0087_0180 + 0xF8;
/// O que está apertado, depois do mapa de botões do jogo (64 bits).
pub const HELD: u64 = 0x0086_2F08;
/// O que acabou de ser apertado, nos mesmos bits.
pub const PRESSED: u64 = HELD + 8;
/// Os mesmos bits, no ritmo dos menus: ao apertar e, segurando, de tempo em tempo.
pub const REPEATED: u64 = HELD + 0x18;
/// Os que os menus contam como apertados agora.
pub const TAPPED: u64 = HELD + 0x20;
/// Qual tela do jogo está aberta: 0, nenhuma; a maleta, o mapa, o mercador…
pub const SCREEN: u64 = 0x0087_AD04;
/// 1 quando o jogo mira pelo ponteiro do mouse, por outro caminho.
pub const POINTER_AIM: u64 = 0x00E2_24B0;
/// O que a câmera e o personagem usam para saber se há parede.
pub const WORLD: u64 = 0x007F_9A7C;

/// A mira de cima a baixo do braço, de -1 a 1: a pedida e a que a pose usa.
pub const ARM: [u64; 2] = [0x0087_A7D8, 0x0087_A7D4];

/// Bits de [`HELD`].
pub mod held {
    pub const FORWARD: u32 = 0x1;
    pub const BACK: u32 = 0x2;
    pub const RIGHT: u32 = 0x4;
    pub const LEFT: u32 = 0x8;
    /// `R`; mirando, o jogo só travava a mira com ela.
    pub const RELOAD: u32 = 0x20;
    pub const RUN: u32 = 0x40;
    pub const FIRE: u32 = 0x80;
    /// Meia-volta.
    pub const AROUND: u32 = 0x100;
    pub const ASHLEY: u32 = 0x200;
    /// Usar, pegar, chutar: a da partida e a dos avisos.
    pub const USE: u32 = 0x400 | 0x8_0000;
    pub const BAG: u32 = 0x1000;
    pub const MAP: u32 = 0x20_0000;
    pub const AIM: u32 = 0x10;
    pub const KNIFE: u32 = 0x800;
}

/// Bits de [`HELD`] que os menus leem: os dois jeitos de cada direção, e voltar.
pub mod menu {
    pub const UP: u64 = 0x8_0000_0000 | 0x100_0000;
    pub const DOWN: u64 = 0x4_0000_0000 | 0x200_0000;
    pub const RIGHT: u64 = 0x2_0000_0000 | 0x400_0000;
    pub const LEFT: u64 = 0x1_0000_0000 | 0x800_0000;
    pub const BACK: u64 = 0x4000_0000;
}

/// Funções, com o começo de cada uma: se não bater, o jogo não é o que conhecemos.
pub mod function {
    /// A câmera da partida, uma vez por quadro (`thiscall`, sem argumentos).
    pub const CAMERA: (u64, &[u8]) = (
        0x0019_E130,
        &[0x55, 0x8B, 0xEC, 0x81, 0xEC, 0x9C, 0x01, 0x00, 0x00],
    );
    /// Onde uma linha bate no cenário (`thiscall`, seis argumentos).
    pub const LINE: (u64, &[u8]) = (
        0x0019_4160,
        &[0x55, 0x8B, 0xEC, 0x8B, 0x45, 0x10, 0x56, 0x8B, 0x75, 0x14],
    );
    /// Do controle, do teclado e do mouse para [`super::HELD`] (`cdecl`, sem argumentos).
    pub const KEYS: (u64, &[u8]) = (
        0x0056_7360,
        &[0x55, 0x8B, 0xEC, 0x81, 0xEC, 0x7C, 0x05, 0x00, 0x00],
    );
    /// Põe nos ossos a pose de um movimento (`cdecl`: corpo, movimento e mais um).
    pub const POSE: (u64, &[u8]) = (
        0x0026_1D60,
        &[0x55, 0x8B, 0xEC, 0x81, 0xEC, 0xAC, 0x00, 0x00, 0x00],
    );
    /// Se a recarga foi pedida, mirando (`cdecl`, sem argumentos).
    pub const RELOAD: (u64, &[u8]) = (0x0027_C9A0, &[0xA1]);
    /// O que vem depois do endereço que ela lê: ele muda conforme onde o jogo carrega.
    pub const RELOAD_REST: (u64, &[u8]) =
        (RELOAD.0 + 5, &[0x33, 0xC9, 0x83, 0xE0, 0x10, 0x83, 0x3D]);
    /// As tarefas do quadro (`thiscall`, sem argumentos): antes delas nada foi desenhado.
    pub const FRAME: (u64, &[u8]) = (0x002C_4440, &[0x55, 0x8B, 0xEC, 0x51, 0x80, 0x3D]);
    /// O balanço da mira (`cdecl`: personagem, modo, a mira do braço, a de lado).
    pub const SWAY: (u64, &[u8]) = (
        0x0028_4330,
        &[
            0x55, 0x8B, 0xEC, 0x8B, 0x45, 0x08, 0x56, 0x8B, 0x75, 0x10, 0xD9, 0x06,
        ],
    );
    /// Um tiro (`cdecl`: quem atira, de onde, para onde, a arma e mais dois).
    pub const SHOT: (u64, &[u8]) = (
        0x0028_6C40,
        &[0x55, 0x8B, 0xEC, 0x81, 0xEC, 0xD8, 0x00, 0x00, 0x00, 0xA1],
    );
    /// A linha do laser (`thiscall`: começo e fim).
    pub const LASER: (u64, &[u8]) = (0x0033_DC60, &[0x55, 0x8B, 0xEC, 0x83, 0xEC, 0x38, 0xA1]);
    /// Se o golpe de quem anda em pé acertou, e se o fogo da tocha dele acertou.
    pub const BLOW: (u64, &[u8]) = (0x0005_5BE0, &[0x55, 0x8B, 0xEC, 0x83, 0xEC]);
    pub const TORCH: (u64, &[u8]) = (0x0005_6F30, &[0x55, 0x8B, 0xEC, 0x83, 0xEC, 0x40]);
    /// Onde uma linha acerta, no cenário ou num inimigo; corta o fim dela ali (`cdecl`, seis argumentos).
    pub const HIT: (u64, &[u8]) = (0x001B_C050, &[0x55, 0x8B, 0xEC, 0x83, 0xEC, 0x6C, 0xA1]);
}

/// A maleta e a arma na mão.
pub mod items {
    pub const BAG: u64 = 0x0087_0FD4;
    /// Na maleta: o item na mão, de quem ela é, o primeiro item e quantos são.
    pub const EQUIPPED: u64 = 0x0C;
    pub const WHO: u64 = 0x13;
    pub const FIRST: u64 = 0x14;
    pub const COUNT: u64 = 0x1C;
    /// Um item: número (2), quantidade (2), em uso (1), de quem (1) … na maleta (o último).
    pub const SIZE: u32 = 14;
    /// Põe um item na mão (`thiscall`: maleta, item).
    pub const EQUIP: (u64, &[u8]) = (
        0x0030_80A0,
        &[
            0x55, 0x8B, 0xEC, 0x83, 0xEC, 0x08, 0x56, 0x8B, 0x75, 0x08, 0x57, 0x8B, 0xF9,
        ],
    );
    /// Mostra a arma nova (`cdecl`, sem argumentos).
    pub const SHOW: (u64, &[u8]) = (
        0x0036_8A00,
        &[0x55, 0x8B, 0xEC, 0x83, 0xEC, 0x08, 0x0F, 0xB7, 0x05],
    );
    /// Se a maleta pode abrir agora (`thiscall`: personagem).
    pub const MAY_OPEN: (u64, &[u8]) = (
        0x0027_BEA0,
        &[0x80, 0xB9, 0xFC, 0x00, 0x00, 0x00, 0x00, 0x75],
    );
    /// No personagem, o que ele segura; nisso, o objeto da arma; na tabela dele, a pergunta se há o que recarregar.
    pub const HELD: u64 = 0x7D8;
    pub const OBJECT: u64 = 0x34;
    pub const RELOADABLE: u64 = 0x4C;
    pub const CODE_END: u64 = 0x0070_7200;
}

/// Os ossos: uma corrente, do corpo ao primeiro e de cada um ao próximo.
pub mod bones {
    pub const NEXT: u64 = 0xF4;
    pub const PLACE: u64 = 0x94;
    pub const TURN: u64 = 0xA0;
    /// No corpo: o movimento dele e, por cima, o da mira.
    pub const BODY: u64 = 0x1D8;
    pub const LAYER: u64 = 0x2A8;
    /// No movimento: com este bit, ele só mexe em parte do corpo.
    pub const FLAGS: u64 = 0x44;
    pub const PARTIAL: u32 = 0x8000_0000;
    /// Em Leon: o quadril, e a coxa de cada perna; o joelho e o pé vêm logo depois dela.
    pub const HIPS: usize = 17;
    pub const LEGS: [usize; 2] = [18, 22];
    pub const LAST: usize = 25;
}

/// No personagem.
pub mod body {
    pub const POSITION: u64 = 0x94;
    /// Para onde ele olha, em radianos: `atan2(x, z)`.
    pub const YAW: u64 = 0xA4;
    /// O que ele está fazendo: quatro números, do geral ao detalhe.
    pub const DOING: u64 = 0xFC;
    /// Destes, o segundo, no barco.
    pub const RIDING: u8 = 0xF;
    /// A velocidade da animação do corpo: 1 é a do jogo.
    pub const PACE: u64 = 0x298;
}

/// Num inimigo.
pub mod foe {
    pub const FLAGS: u64 = 4;
    pub const ALIVE: u32 = 0x601;
    pub const KIND: u64 = 0x100;
    /// A vida (16 bits).
    #[cfg(debug_assertions)]
    pub const LIFE: u64 = 0x324;
    /// Quanto falta para o próximo ataque, em trinta avos de segundo. Só nos que ficam em pé.
    pub const NEXT_BLOW: u64 = 0x7A8;
}

/// No estado geral.
pub mod state {
    /// Os pontos da dificuldade que o jogo ajusta sozinho, de 0 a 10999.
    pub const HARDNESS: u64 = 0x4F94;
    /// O tempo do quadro: 1 é um trinta avos de segundo.
    pub const TIME: u64 = 0x70;
}

/// No controle da câmera.
pub mod camera {
    /// Qual câmera vale neste quadro: 10 é a da partida.
    pub const MODE: u64 = 0x34;
    /// A de quem olha pela luneta, e a que leva o olho até ela.
    pub const SCOPE: [u8; 2] = [16, 17];
    /// Olho, alvo, inclinação e abertura.
    pub const POINT: u64 = 0x38;
    /// O mesmo, dentro da câmera da partida.
    pub const OWN_POINT: u64 = 0xA4;
}

/// Pegar itens: as duas rotinas (com e sem modelo no chão) e o que elas chamam.
pub mod pickup {
    /// O começo (`cdecl`: o que se pega), e onde está o número do item nele.
    pub const START: (u64, &[u8]) = (0x002B_CDB0, &[0x55, 0x8B, 0xEC, 0x56, 0x8B, 0x75, 0x08]);
    pub const ENTRY_ITEM: u64 = 0x78;
    /// Onde elas põem a mensagem.
    pub const MESSAGES: [u64; 16] = [
        0x002B_B810,
        0x002B_B8B0,
        0x002B_B900,
        0x002B_B965,
        0x002B_B9AA,
        0x002B_B9D8,
        0x002B_BA82,
        0x002B_BB1D,
        0x002B_C4D1,
        0x002B_C571,
        0x002B_C5C5,
        0x002B_C61A,
        0x002B_C673,
        0x002B_C6A1,
        0x002B_C74B,
        0x002B_C7E6,
    ];
    /// A mensagem (`thiscall`: texto, x, y, jeito, lugar, cor, formato), e tirar a de um lugar.
    pub const SAY: u64 = 0x0031_8DE0;
    pub const UNSAY: u64 = 0x0031_6F60;
    /// O objeto das mensagens, e um lugar nele que a partida não usa.
    pub const MESSAGES_OBJECT: u64 = 0x0081_7830;
    pub const SLOT: u32 = 3;
    /// No jeito: a mensagem espera um sim ou não.
    pub const QUESTION: u32 = 0x2700;
    /// A resposta: 1, sim; 2, não.
    pub const ANSWER: u64 = 0x0081_7931;
    /// "Você pegou".
    pub const GOT: u32 = 0x15;
    /// Onde o item aparece na tela escura, e a função.
    pub const LOOK_AT: u64 = 0x002B_BC1C;
    pub const LOOK: u64 = 0x0022_B340;
    /// Onde elas guardam na maleta, e a função (`cdecl`: item, quantos, tamanho da maleta).
    pub const STORES: [u64; 2] = [0x002B_BCEF, 0x002B_C8BE];
    pub const STORE: u64 = 0x0028_C4D0;
    /// Os dados de um item (`cdecl`: número, onde pôr); o tipo é o terceiro byte.
    pub const ABOUT: u64 = 0x0030_57D0;
    pub const SOUND: u64 = 0x0056_E230;
    /// As pedras que não encaixam em nenhum tesouro.
    pub const SMALL_STONES: [u16; 2] = [86, 87];
}

/// O aviso do que se pode fazer ("abrir", "pular").
pub mod prompt {
    /// Que desenho o aviso de usar tem fora da mira pelo ponteiro: o segundo do par dele, numa tabela.
    pub const ICON_OF_USE: u64 = 0x007F_BFF3;
    /// O do jogo (o X, ou a tecla) e o do A.
    pub const ICON_USE: u8 = 0x21;
    pub const ICON_A: u8 = 0x0C;
    /// O que a pessoa usou por último: 0 o teclado, 1 o mouse, 2 e 3 o controle.
    pub const LAST_USED: u64 = 0x0080_6F44;
    /// Os desenhos da tela: quantas peças cabem, onde está a primeira e o tamanho de cada uma.
    #[cfg(debug_assertions)]
    pub const DRAWINGS: u64 = 0x0085_9788;
    #[cfg(debug_assertions)]
    pub const PIECES: u64 = 0x50;
    #[cfg(debug_assertions)]
    pub const PIECE: u32 = 0x144;
    /// O aviso que está na tela, para o jogo saber se mudou.
    pub const LAST_KIND: u64 = 0x0085_10B6;
}

/// Apertar depressa: a pergunta do jogo (`cdecl`: que botões), e onde a resposta soma um tanto fixo.
pub mod mash {
    pub const PRESSED: u64 = 0x0056_5CE0;
    /// Subir depois do vagonete e depois da estátua (dois), e o fim da luta de facas.
    pub const PLACES: [u64; 4] = [0x0033_BB15, 0x0045_B09C, 0x0045_B22B, 0x0040_4864];
}
