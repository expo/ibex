//! Analyze and lower the modules of a large graph on every core.
//!
//! @ref LLP 0019.003#6-source-loader — compile a large source graph on every core

use std::sync::Mutex;

use ibex_bc::fork::{ForkMark, ForkMerge};
use ibex_bc::{FuncBuild, LineEntry, ModuleBuilder};
use oxc_ast::ast::Program;
use oxc_semantic::Semantic;

use crate::debug_info::LineIndex;
use crate::lower::Lower;
use crate::pool::Pools;
use crate::scope::{Analysis, ModulePlan};
use crate::{CancelPoint, CompileOptions, Result};

/// Starting threads costs more than lowering a small graph.
const MIN_FUNCTIONS: usize = 1024;
const CHUNK: usize = 32;

/// Lets another thread use syntax trees that the parser has finished with.
struct Carry<T>(T);

// SAFETY: Oxc trees are not `Send` or `Sync` only because their nodes hold their
// symbol, scope and reference ids in `Cell`s and share one arena. The semantic builder
// sets those ids before a tree gets here. Analysis and lowering only read them and never
// allocate in the arena. Nothing else reachable from an `Analysis`, a `LineIndex` or the
// options has interior mutability, except the boundary report, which `lower` excludes.
unsafe impl<T> Send for Carry<T> {}
// SAFETY: As above.
unsafe impl<T> Sync for Carry<T> {}

impl<T> Carry<T> {
    fn get(&self) -> &T {
        &self.0
    }
    fn into(self) -> T {
        self.0
    }
}

pub(crate) type Input<'a> = (&'a Program<'a>, Semantic<'a>, ModulePlan);

/// Analyze each module. The first error in module order wins.
pub(crate) fn analyze<'a>(inputs: Vec<Option<Input<'a>>>, shared: bool) -> Result<Vec<Option<Analysis<'a>>>> {
    let functions: usize = inputs.iter().flatten().map(|(_, s, _)| s.scoping().scopes_len()).sum();
    let run = |(program, semantic, plan): Input<'a>| {
        Analysis::new_with_module(program, semantic, Some(plan), String::new(), shared)
    };
    if functions < MIN_FUNCTIONS {
        return inputs.into_iter().map(|input| input.map(run).transpose()).collect();
    }
    let slots: Vec<_> = inputs.into_iter().map(|input| Mutex::new(Some(Carry(input)))).collect();
    let (analyses, _) = ibex_bc::parallel::map(slots.len(), 1, || (), |(), index| {
        let input = slots[index].lock().unwrap().take().unwrap().into();
        Carry(input.map(run).transpose())
    });
    analyses.into_iter().map(|(_, analysis)| analysis.into()).collect()
}

type LoweredFunction = (FuncBuild, Vec<LineEntry>, ForkMark);

/// Functions lowered ahead of time, in order.
pub(crate) struct Lowered {
    functions: std::vec::IntoIter<(usize, LoweredFunction)>,
    merges: Vec<ForkMerge>,
}

/// Lower every function of `analyses`. None means the caller lowers them one at a time,
/// because there are few or because one failed and the caller reports the first error.
pub(crate) fn lower<'a>(
    module: &ModuleBuilder,
    pools: &Pools,
    analyses: &[Option<Analysis<'a>>],
    lines: &[Option<LineIndex<'_>>],
    fn_bases: &[u16],
    opts: &CompileOptions,
) -> Option<Lowered> {
    let functions: Vec<(usize, u16)> = analyses
        .iter()
        .enumerate()
        .flat_map(|(id, a)| (0..a.as_ref().map_or(0, |a| a.functions.len())).map(move |f| (id, f as u16)))
        .collect();
    if functions.len() < MIN_FUNCTIONS || opts.check_boundaries {
        return None;
    }
    #[cfg(test)]
    if tests::SERIAL.get() {
        return None;
    }
    let base = module.fork_mark();
    let shared = Carry((analyses, lines, module, pools, opts));
    let (lowered, forks) = ibex_bc::parallel::map(
        functions.len(),
        CHUNK,
        || (shared.get().2.fork(), shared.get().3.clone()),
        |(fork, pools), index| {
            let (analyses, lines, _, _, opts) = shared.get();
            let (id, function) = functions[index];
            let analysis = analyses[id].as_ref().unwrap();
            opts.check_cancelled(CancelPoint::Lower).ok()?;
            let (function, lines) = Lower::new_with_base(fork, pools, analysis, function, fn_bases[id])
                .and_then(|l| l.compile(analysis.functions[function as usize], lines[id].as_ref().unwrap()))
                .ok()?;
            Some((function, lines, fork.fork_mark()))
        },
    );
    let functions: Option<Vec<_>> = lowered.into_iter().map(|(worker, f)| Some((worker, f?))).collect();
    Some(Lowered {
        functions: functions?.into_iter(),
        merges: forks.into_iter().map(|(fork, _)| ForkMerge::new(fork, base)).collect(),
    })
}

impl Lowered {
    /// Merge the next function. None means the caller must lower this one itself.
    pub(crate) fn next(
        &mut self,
        module: &mut ModuleBuilder,
        pools: &mut Pools,
    ) -> Result<Option<(FuncBuild, Vec<LineEntry>)>> {
        let (worker, (mut function, lines, end)) = self.functions.next().expect("one result per function");
        let merge = &mut self.merges[worker];
        let added = merge.added(end);
        for number in added.consts {
            pools.constant(module, number)?;
        }
        for _ in 0..added.objects {
            pools.object()?;
        }
        for _ in 0..added.arrays {
            pools.array()?;
        }
        if merge.merge(module, &mut function, end) {
            return Ok(Some((function, lines)));
        }
        // Emitting the function again adds its templates again.
        pools.remove_templates(added.objects, added.arrays);
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::fmt::Write;

    use crate::{CompileOptions, compile_module};

    thread_local! {
        pub(super) static SERIAL: Cell<bool> = const { Cell::new(false) };
    }

    fn same(source: &str) -> Result<Vec<u8>, String> {
        let compile = |serial| {
            SERIAL.set(serial);
            let result = compile_module(source, &CompileOptions::default()).map_err(|e| e.to_string());
            SERIAL.set(false);
            result
        };
        let parallel = compile(false);
        assert!(parallel == compile(true), "parallel and serial lowering differ");
        parallel
    }

    /// `literals` strings in each of 2,000 functions, with constants, templates,
    /// captures, classes and resumable functions around them.
    fn source(literals: usize) -> String {
        let mut out = String::from("let total = 0;\n");
        for i in 0..2000 {
            write!(out, "export function f{i}(a) {{ const s = [").unwrap();
            for j in 0..literals {
                write!(out, "'v{}',", i * literals + j).unwrap();
            }
            writeln!(
                out,
                "]; total += {i}.5; const o = {{ x: {i}, k{}: 'v{}', \u{e9}: [1, 'z{i}', null] }}; \
                 return a ? s.map(v => v + o.x) : typeof a === 'undefined' ? o : o.k{}; }}",
                i % 97, i / 3, i % 97
            )
            .unwrap();
            if i % 10 == 0 {
                writeln!(
                    out,
                    "class C{i} {{ #p = {i}; get p() {{ return this.#p + {}.25; }} }} \
                     export async function* g{i}() {{ yield new C{i}().p; await 'w{i}'; }}",
                    i % 7
                )
                .unwrap();
            }
        }
        out
    }

    #[test]
    fn merged_functions_match_serial_lowering() {
        same(&source(3)).unwrap();
    }

    #[test]
    fn a_function_lowered_again_counts_its_templates_once() {
        // Every worker starts past the 16-bit string limit, so every function is redone.
        let mut out = String::from("const names = [");
        (0..70_000).for_each(|i| write!(out, "'v{i}',").unwrap());
        out.push_str("];\n");
        for i in 0..2000 {
            write!(out, "export function f{i}() {{ return [").unwrap();
            (0..20).for_each(|j| write!(out, "{{ a: {j} }},").unwrap());
            out.push_str("]; }\n");
        }
        same(&out).unwrap();
    }

    #[test]
    fn ids_past_the_16_bit_limit_match_serial_lowering() {
        same(&source(40)).unwrap();
        // The message operand is 16-bit, so this fails the same way in both.
        let mut late = source(40);
        late.push_str("export function last() { const fixed = 1; fixed = 2; }");
        let _ = same(&late);
    }
}
