//! Reuse of pure recursive calls with scalar results. The enclosing region
//! must still execute the loop, build the arguments and commit its writes.
//! @ref LLP 0033#7-reusing-recursive-scalar-results — guard the graph read by the region.
use super::region::Gen;
use std::collections::BTreeSet;
use std::fmt::Write;

#[derive(Default)]
pub(super) struct Plan {
    pub calls: BTreeSet<u32>,
    pub writes: bool,
    pub opaque: bool,
    pub inputs: Vec<(String, &'static str)>,
    pub outputs: Vec<(String, &'static str)>,
    pub params: String,
}

impl Plan {
    fn eligible(&self, id: u32) -> bool {
        !self.opaque
            && !self.writes
            && self.calls.len() == 1
            && self.calls.contains(&id)
            && self.inputs.len() < 40
            && (1..=5).contains(&self.outputs.len())
            && self.outputs.iter().all(|(_, ty)| *ty != "uint64_t")
    }
}

pub(super) fn select(g: &mut Gen<'_>) {
    for &root in &g.roots {
        let parent = &g.reuse[root as usize];
        if parent.opaque || parent.calls.len() != 1 {
            continue;
        }
        let child = *parent.calls.first().unwrap();
        if !g.roots.contains(&child) && g.reuse[child as usize].eligible(child) {
            g.record.insert(root);
            g.cached.insert(child);
        }
    }
}

pub(super) fn emit(out: &mut String, g: &Gen<'_>, id: u32) {
    let code = &g.clone_bodies[id as usize];
    if !g.cached.contains(&id) {
        out.push_str(code);
        return;
    }
    let plan = &g.reuse[id as usize];
    let name = format!("{}_sc{id}", g.prefix);
    // Recursive descendants execute normally. Only a direct call from a
    // recording entry can observe or populate the table.
    out.push_str(&code.replacen(&format!("int {name}("), &format!("int {name}_body("), 1));
    let _ = writeln!(
        out,
        "static __attribute__((noinline)) int {name}(SpecCx *restrict cx{}) {{",
        plan.params
    );
    out.push_str("    SrCall *saved = NULL; uint32_t start = cx->fuel;\n    if (cx->depth == 1 && cx->reuse) {\n        int valid = 1; uint64_t key[SR_WORDS];\n");
    for (i, (arg, ty)) in plan.inputs.iter().enumerate() {
        let expr = match *ty {
            "double" => format!("f64_to_u64({arg})"),
            "uint64_t" => format!("sr_key(cx, {arg}, &valid)"),
            _ => arg.clone(),
        };
        let _ = writeln!(out, "        key[{i}] = {expr};");
    }
    let _ = writeln!(
        out,
        "        saved = sr_next(cx, key, {}u, valid);",
        plan.inputs.len()
    );
    out.push_str("        if (saved && !cx->reuse->recording) {\n");
    for (i, (arg, ty)) in plan.outputs.iter().enumerate() {
        let _ = writeln!(
            out,
            "            memcpy({arg}, &saved->result[{i}], sizeof({ty}));"
        );
    }
    out.push_str("            return 1;\n        }\n    }\n");
    let _ = write!(out, "    if (!{name}_body(cx");
    for (arg, _) in plan.inputs.iter().chain(&plan.outputs) {
        let _ = write!(out, ", {arg}");
    }
    out.push_str(")) return 0;\n    if (saved) {\n        saved->cost = cx->fuel - start;\n");
    for (i, (arg, ty)) in plan.outputs.iter().enumerate() {
        let _ = writeln!(
            out,
            "        memcpy(&saved->result[{i}], {arg}, sizeof({ty}));"
        );
    }
    out.push_str("    }\n    return 1;\n}\n");
}
