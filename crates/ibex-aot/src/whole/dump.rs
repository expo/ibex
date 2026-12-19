//! Text form of the analysis result, for tests and for looking at what it proved.

use super::heap::{Kind, LOCAL};
use super::solve::Solver;
use super::types::*;

impl Solver<'_> {
    pub(crate) fn fn_name(&self, f: u32) -> String {
        let m = &self.funcs[f as usize].fa.meta;
        format!("{}#{f}", self.name(self.sid(m.name_str)))
    }

    pub(crate) fn obj_name(&self, o: u32) -> String {
        let l = if o & LOCAL != 0 { "!" } else { "" };
        let id = o & !LOCAL;
        let x = &self.objs[id as usize];
        let n = match &x.kind {
            Kind::Global => "global".into(),
            Kind::Native(p) => p.clone(),
            Kind::Closure(f) => format!("fn {}", self.fn_name(*f)),
            Kind::Proto(c) => format!("proto of {}", self.obj_name(*c)),
            Kind::Inst(c) => match self.objs[*c as usize].kind {
                Kind::Closure(f) => format!("new {}", self.fn_name(f)),
                _ => "new ?".into(),
            },
            k => format!("{k:?}"),
        };
        format!("{l}{n}@{}:{}/{id}", x.site.0 as i32, x.site.1)
    }

    pub(crate) fn show(&self, t: Ty) -> String {
        let t = self.types.get(t);
        let mut s = Vec::new();
        for (b, n) in [(INT, "int"), (DBL, "dbl"), (ODD, "odd"), (TRUE, "true"), (FALSE, "false"), (NULL, "null"), (UNDEF, "undef"), (STR, "str"), (SYM, "sym"), (BIG, "big"), (UNK, "unk"), (EMPTY, "empty")] {
            if t.bits & b != 0 {
                let r = if t.rare & b != 0 { "?" } else { "" };
                let range = if b == INT && (t.lo != -SAFE || t.hi != SAFE) { format!("[{},{}]", t.lo, t.hi) } else { String::new() };
                s.push(format!("{n}{range}{r}"));
            }
        }
        if t.objs.len() > 6 {
            s.push(format!("{} objects: {}, {}..", t.objs.len(), self.obj_name(t.objs[0]), self.obj_name(t.objs[1])));
        } else {
            s.extend(t.objs.iter().map(|&o| self.obj_name(o)));
        }
        s.join("|")
    }
}
