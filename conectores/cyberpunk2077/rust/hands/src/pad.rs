//! O controle comum do [`mb_vr_hands::pad`], com o que cada botão é no Cyberpunk.
//!
//! | No headset | No jogo |
//! | --- | --- |
//! | apertar os dois analógicos juntos | LB + RB (Sandevistan, Berserk) |
//! | menu segurado + apertar o analógico direito | os dois analógicos apertados (modo foto) |

pub use mb_vr_hands::pad::*;

pub const KEYS: Keys = Keys {
    both_sticks: button::LB | button::RB,
    menu_and_stick: button::L3 | button::R3,
    uses: [button::X, button::Y],
    // Segurado, o Y abre a roda de armas, e o analógico direito escolhe nela.
    stick_picks: button::Y,
};

/// O esquema de controle escolhido nas opções do jogo. Só mudam agachar, mergulhar e o golpe rápido; os outros botões que nós
/// apertamos são os mesmos nos três (`inputUserMappings.xml` e `inputContexts.xml`).
///
/// | | `Legacy` e `Agile` | `Alternative`, o de fábrica |
/// | --- | --- | --- |
/// | agachar, mergulhar | B | analógico direito apertado |
/// | golpe rápido | analógico direito apertado | LB |
/// | esquivar | B | B |
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Scheme {
    Legacy,
    Agile,
    #[default]
    Alternative,
}

impl Scheme {
    /// Na ordem da opção `InputSchemesMode`.
    pub const ALL: [Self; 3] = [Self::Legacy, Self::Agile, Self::Alternative];

    pub fn quick_melee(self) -> u16 {
        match self {
            Self::Legacy | Self::Agile => button::R3,
            Self::Alternative => button::LB,
        }
    }
}

/// Os pedidos deste processo.
pub(crate) static REQUESTS: Requests = Requests::new();
