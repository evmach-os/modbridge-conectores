//! Os campos da câmera do jogo. As contas das lentes são do [`mb_vr::lens`].

pub use mb_vr::lens::*;

/// Campos da câmera de desenho (`0x3E0` bytes).
pub mod camera {
    /// Campo de visão vertical, em graus. Zero = câmera sem perspectiva.
    pub const FOV: usize = 0x20;
    /// Largura sobre altura.
    pub const ASPECT: usize = 0x28;
    pub const ZOOM: usize = 0x2C;
    /// Deslocamento da imagem, de -1 a 1.
    pub const SHIFT_X: usize = 0x30;
    pub const SHIFT_Y: usize = 0x34;
    pub const PROJECTION: usize = 0x190;
    /// 1 = esquerdo, 2 = direito.
    pub const EYE: usize = 0x398;
    /// Bit 0: tem as câmeras dos olhos. Bit 1: é a câmera de um olho.
    pub const FLAGS: usize = 0x399;
    /// Distância entre os olhos e até onde eles convergem, em metros.
    pub const SEPARATION: usize = 0x3C0;
    pub const CONVERGENCE: usize = 0x3C4;
    pub const LEFT: usize = 0x3D0;
    pub const RIGHT: usize = 0x3D8;
    pub const SIZE: usize = 0x3E0;
}

/// Longe o bastante para os dois olhos olharem em paralelo, como no headset.
pub const PARALLEL: f32 = 1.0e6;
