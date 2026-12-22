//! @ref LLP 0037.000.000#3 — track a value across block arguments,
//! including a backedge that passes the same argument to itself.
use super::*;

impl Flow<'_> {
    /// Find the one instruction reaching this use. No instruction at
    /// function entry defines an initial parameter. A unique instruction
    /// can execute many times, so this is not an object identity proof.
    pub(crate) fn producer(&self, i: usize, reg: u8) -> Option<usize> {
        let mut work = vec![self.step(i).input(reg)?];
        let mut seen = BTreeSet::new();
        let mut definition = None;
        while let Some(value) = work.pop() {
            match value.origin {
                Origin::Operation(pc) => {
                    let source = self.body.pc_to_idx[&pc];
                    if definition
                        .replace(source)
                        .is_some_and(|other| other != source)
                    {
                        return None;
                    }
                }
                Origin::Parameter(pc) => {
                    if pc == 0 || seen.len() >= 1024 {
                        return None;
                    }
                    if !seen.insert((pc, value.register)) {
                        continue;
                    }
                    let mut any = false;
                    for edge in self
                        .blocks
                        .iter()
                        .flat_map(|b| &b.successors)
                        .filter(|e| e.target == pc)
                    {
                        work.push(lookup(&edge.arguments, value.register)?);
                        any = true;
                    }
                    if !any {
                        return None;
                    }
                }
            }
        }
        definition
    }
}
