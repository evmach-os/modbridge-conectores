//! A mira de ferro de cada arma: a altura dela sobre o cano e a distância entre a alça e a massa, medidas no modelo do jogo.
//! Sem o laser, a pessoa mira por ela, e a bala tem de cair onde ela aponta. As contas são de `mb_vr_hands::aim`.

use mb_vr_hands::aim::Sights;

/// Número da arma, altura sobre o cano e distância entre a alça e a massa, em metros.
const KNOWN: &[(i32, f32, f32)] = &[
    (4000, 0.017, 0.16),
    (4002, 0.014, 0.18),
    (4003, 0.013, 0.15),
    (4100, 0.020, 0.65),
    (4101, 0.014, 0.50),
    (4400, 0.028, 0.68),
    (4500, 0.018, 0.24),
    (4502, 0.014, 0.30),
];

/// A de uma arma sem mira conhecida é a linha do próprio cano.
pub fn of(weapon: i32) -> Sights {
    let known = KNOWN.iter().find(|k| k.0 == weapon);
    known.map_or(Sights::level(0.0, 0.1), |&(_, up, back)| {
        Sights::level(up, back)
    })
}
