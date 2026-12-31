//! Mapa hash do motor.
//!
//! Cabeçalho: baldes (ptr, +0), quantidade (+8), capacidade (+0xC), nós (ptr, +0x10), nós alocados (+0x18), tamanho do
//! nó (+0x1C). Nó: próximo (i32), hash (u32, +4), chave (+8). `-1` encerra a corrente.

use crate::memory::{Memory, is_object_address, u32_at, u64_at};

const END: u32 = u32::MAX;
const MAX_BUCKETS: u32 = 1 << 20;

/// Cabeçalho lido de uma vez.
#[derive(Debug, Clone, Copy)]
pub struct EngineMap {
    buckets: u64,
    pub count: u32,
    capacity: u32,
    nodes: u64,
    node_capacity: u32,
    stride: u32,
}

impl EngineMap {
    pub fn open<M: Memory>(mem: &M, addr: u64) -> Option<EngineMap> {
        let h: [u8; 0x20] = mem.array(addr)?;
        let map = EngineMap {
            buckets: u64_at(&h, 0)?,
            count: u32_at(&h, 8)?,
            capacity: u32_at(&h, 0xC)?,
            nodes: u64_at(&h, 0x10)?,
            node_capacity: u32_at(&h, 0x18)?,
            stride: u32_at(&h, 0x1C)?,
        };
        if map.count == 0 {
            return Some(map); // vazio: os ponteiros podem ser nulos
        }
        let sane = is_object_address(map.buckets)
            && is_object_address(map.nodes)
            && map.capacity <= MAX_BUCKETS
            && map.capacity > 0
            && map.count <= map.node_capacity
            && map.node_capacity <= MAX_BUCKETS
            && (0x10..=0x1000).contains(&map.stride);
        sane.then_some(map)
    }

    /// Endereço do nó cuja chave (os 8 primeiros bytes) é `key` e que satisfaz `extra`.
    pub fn find<M: Memory>(
        &self,
        mem: &M,
        hash: u32,
        key: u64,
        extra: impl Fn(u64) -> bool,
    ) -> Option<u64> {
        if self.count == 0 {
            return None;
        }
        let mut i = mem.u32(self.buckets + u64::from(hash % self.capacity) * 4)?;
        for _ in 0..=self.node_capacity {
            if i == END || i >= self.node_capacity {
                return None;
            }
            let node = self.nodes + u64::from(i) * u64::from(self.stride);
            let h: [u8; 0x10] = mem.array(node)?;
            if u32_at(&h, 4)? == hash && u64_at(&h, 8)? == key && extra(node) {
                return Some(node);
            }
            i = u32_at(&h, 0)?;
        }
        None // corrente em círculo: memória mudou no meio da leitura
    }

    /// Todos os nós, copiados em bloco. `None` se a memória não puder ser lida ou for incoerente.
    pub fn nodes<M: Memory>(&self, mem: &M) -> Option<Vec<Vec<u8>>> {
        if self.count == 0 {
            return Some(Vec::new());
        }
        let stride = self.stride as usize;
        let buckets = mem.block(self.buckets, self.capacity as usize * 4)?;
        let blob = mem.block(self.nodes, self.node_capacity as usize * stride)?;
        let mut out = Vec::with_capacity(self.count as usize);
        for b in 0..self.capacity as usize {
            let mut i = u32_at(&buckets, b * 4)?;
            while i != END {
                let start = i as usize * stride;
                let node = blob.get(start..start + stride)?;
                if out.len() >= self.count as usize {
                    return Some(out);
                }
                i = u32_at(node, 0)?;
                out.push(node.to_vec());
            }
        }
        Some(out)
    }
}
