//! Os personagens criados por script: quem são, quantos cabem e quando devem sair.

use std::collections::HashSet;

/// Um por vez custa pouco; mais que isto pesa no jogo e na IA dele.
pub const LIMIT: usize = 8;

/// Os recém-criados que já têm dono, da partida `world`. Vale para todos os conjuntos: dois pedidos iguais ao mesmo tempo não
/// podem ficar com o mesmo personagem.
#[derive(Debug, Default)]
pub struct Claimed {
    world: u64,
    ids: HashSet<u64>,
}

impl Claimed {
    /// Falso = já é de outro pedido.
    pub fn claim(&mut self, world: u64, id: u64) -> bool {
        if self.world != world {
            self.ids.clear();
            self.world = world;
        }
        self.ids.insert(id)
    }

    /// Foi embora. O jogo reaproveita quem saiu: o próximo pedido pode trazer o mesmo id, e aí ele é um recém-criado.
    pub fn release(&mut self, id: u64) {
        self.ids.remove(&id);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    /// `EntityID` do jogo.
    pub id: u64,
    /// O nome que o script deu; vazio = o do jogo.
    pub name: String,
    /// O registro pedido (`Character.Judy`).
    pub kind: String,
}

/// Quem está em jogo, só da partida `world`.
#[derive(Debug)]
pub struct Crew {
    limit: usize,
    /// De quem são, para as mensagens ("personagens criados por script").
    whose: &'static str,
    world: u64,
    members: Vec<Member>,
    /// Pedidos ainda sem personagem.
    waiting: usize,
}

impl Default for Crew {
    fn default() -> Self {
        Crew::new(LIMIT, "personagens criados por script")
    }
}

impl Crew {
    pub fn new(limit: usize, whose: &'static str) -> Self {
        Crew {
            limit,
            whose,
            world: 0,
            members: Vec::new(),
            waiting: 0,
        }
    }

    /// Diz em que partida estamos. Se mudou, os de antes foram embora com ela.
    pub fn enter(&mut self, world: u64) {
        if self.world != world {
            *self = Crew {
                world,
                ..Crew::new(self.limit, self.whose)
            };
        }
    }

    /// Guarda uma vaga para um pedido.
    pub fn reserve(&mut self) -> Result<(), String> {
        if self.members.len() + self.waiting >= self.limit {
            return Err(format!(
                "já há {} {}, que é o limite; remova um antes",
                self.limit, self.whose
            ));
        }
        self.waiting += 1;
        Ok(())
    }

    /// O pedido terminou: com o personagem, ou sem.
    pub fn settle(&mut self, world: u64, member: Option<Member>) {
        if self.world == world {
            self.waiting = self.waiting.saturating_sub(1);
            self.members.extend(member);
        }
    }

    pub fn get(&self, id: u64) -> Option<&Member> {
        self.members.iter().find(|m| m.id == id)
    }

    pub fn rename(&mut self, id: u64, name: String) {
        if let Some(m) = self.members.iter_mut().find(|m| m.id == id) {
            m.name = name;
        }
    }

    pub fn remove(&mut self, id: u64) {
        self.members.retain(|m| m.id != id);
    }

    pub fn ids(&self) -> Vec<u64> {
        self.members.iter().map(|m| m.id).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(id: u64) -> Member {
        Member {
            id,
            name: "Ana".into(),
            kind: "Character.Judy".into(),
        }
    }

    #[test]
    fn respeita_o_limite_contando_os_pedidos() {
        let mut c = Crew::default();
        c.enter(1);
        for i in 0..LIMIT as u64 {
            c.reserve().unwrap();
            if i % 2 == 0 {
                c.settle(1, Some(member(i + 1)));
            }
        }
        assert!(c.reserve().unwrap_err().contains("limite"));
        // Um pedido que falhou devolve a vaga; um personagem removido também.
        c.settle(1, None);
        c.reserve().unwrap();
        assert!(c.reserve().is_err());
        c.remove(1);
        c.reserve().unwrap();
        assert!(c.reserve().is_err());
    }

    #[test]
    fn cada_conjunto_tem_o_seu_limite_tambem_em_outra_partida() {
        let mut c = Crew::new(1, "corpos de amigos");
        for world in [1, 2] {
            c.enter(world);
            c.reserve().unwrap();
            let why = c.reserve().unwrap_err();
            assert!(why.contains("1 corpos de amigos"), "{why}");
        }
    }

    #[test]
    fn um_recem_criado_tem_um_dono_so() {
        let mut c = Claimed::default();
        assert!(c.claim(1, 7) && !c.claim(1, 7) && c.claim(1, 8));
        c.release(7);
        assert!(c.claim(1, 7), "o jogo trouxe o mesmo de volta");
        assert!(c.claim(2, 7), "os ids de outra partida são outros");
    }

    #[test]
    fn outra_partida_comeca_vazia() {
        let mut c = Crew::default();
        c.enter(1);
        c.reserve().unwrap();
        c.settle(1, Some(member(7)));
        c.reserve().unwrap();
        c.enter(1);
        assert_eq!(c.ids(), [7]);
        c.enter(2);
        assert!(c.ids().is_empty() && c.get(7).is_none());
        // A resposta atrasada da partida anterior não entra na nova nem devolve vaga a mais.
        c.settle(1, Some(member(8)));
        assert!(c.ids().is_empty());
    }
}
