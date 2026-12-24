//! @ref LLP 0037.000.001#18-choose-producer-checks-together — certify the minimum cut by an equal flow.
use crate::schema::HEADER;
use sha2::{Digest, Sha256};

pub(super) struct Network {
    pub vertices: usize,
    pub edges: Vec<(u32, u32, u64)>,
}

impl Network {
    pub fn encode(&self, identity: &[u8]) -> Result<Vec<u8>, String> {
        if !(2..=1 << 20).contains(&self.vertices) || self.edges.len() > 1 << 22 {
            return Err("guard budget graph exceeds worker limits".into());
        }
        let mut bytes = vec![0; HEADER];
        bytes[..4].copy_from_slice(b"IXF\x01");
        bytes[4..8].copy_from_slice(&(self.vertices as u32).to_le_bytes());
        bytes[8..12].copy_from_slice(&(self.edges.len() as u32).to_le_bytes());
        for &(from, to, cap) in &self.edges {
            bytes.extend(from.to_le_bytes());
            bytes.extend(to.to_le_bytes());
            bytes.extend(cap.to_le_bytes());
        }
        let digest = Sha256::new()
            .chain_update(identity)
            .chain_update(&bytes)
            .finalize();
        bytes[HEADER - 32..HEADER].copy_from_slice(&digest);
        Ok(bytes)
    }

    pub fn output_size(&self) -> usize {
        HEADER + 8 * self.edges.len()
    }

    // Never trust a worker index, cut, total or sign. Derive the smallest
    // source side of any minimum cut from a feasible, maximum flow.
    pub fn verify(&self, request: &[u8], reply: &[u8]) -> Result<Vec<bool>, String> {
        if reply.len() != self.output_size() || reply[..HEADER] != request[..HEADER] {
            return Err("incomplete or unrelated guard certificate".into());
        }
        let mut balance = vec![0i128; self.vertices];
        let mut residual = vec![Vec::new(); self.vertices];
        for (&(a, b, cap), word) in self.edges.iter().zip(reply[HEADER..].as_chunks::<8>().0) {
            let sent = u64::from_le_bytes(*word);
            if sent > cap {
                return Err("flow exceeds capacity".into());
            }
            let (a, b) = (a as usize, b as usize);
            balance[a] -= i128::from(sent);
            balance[b] += i128::from(sent);
            if sent < cap {
                residual[a].push(b)
            }
            if sent > 0 {
                residual[b].push(a)
            }
        }
        if balance[2..].iter().any(|&x| x != 0) || balance[0] != -balance[1] {
            return Err("flow changes inside graph".into());
        }
        let mut selected = vec![false; self.vertices];
        let mut stack = vec![0];
        selected[0] = true;
        while let Some(v) = stack.pop() {
            for &w in &residual[v] {
                if !selected[w] {
                    selected[w] = true;
                    stack.push(w)
                }
            }
        }
        let cut: i128 = self
            .edges
            .iter()
            .filter(|&&(a, b, _)| selected[a as usize] && !selected[b as usize])
            .map(|&(_, _, cap)| i128::from(cap))
            .sum();
        if selected[1] || cut != balance[1] {
            return Err("guard flow is not optimal".into());
        }
        Ok(selected)
    }
}
