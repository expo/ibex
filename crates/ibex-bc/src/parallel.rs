//! Spread independent per-function work over the host's cores.
//!
//! @ref LLP 0019.003#6-source-loader — compile a large source graph on every core

use std::num::NonZeroUsize;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

const MAX_WORKERS: usize = 8;
const STACK: usize = 16 << 20;

/// Run `f` for every index below `count` and return the results in index order,
/// each with the number of the worker that produced it, plus every worker's state.
///
/// Workers claim `chunk` indexes at a time in increasing order, so the indexes one
/// worker sees always increase. The caller is worker 0. It does everything itself
/// when the work is small or the host cannot start threads.
pub fn map<S: Send, R: Send>(
    count: usize,
    chunk: usize,
    init: impl Fn() -> S + Sync,
    f: impl Fn(&mut S, usize) -> R + Sync,
) -> (Vec<(usize, R)>, Vec<S>) {
    let cores = std::thread::available_parallelism().map_or(1, NonZeroUsize::get);
    let workers = cores.min(MAX_WORKERS).min(count.div_ceil(chunk)).max(1);
    let next = AtomicUsize::new(0);
    let done = Mutex::new((Vec::new(), Vec::new()));
    let work = || {
        let mut state = init();
        let mut out = Vec::new();
        loop {
            let start = next.fetch_add(chunk, Ordering::Relaxed);
            if start >= count {
                break;
            }
            for index in start..(start + chunk).min(count) {
                out.push((index, f(&mut state, index)));
            }
        }
        let mut done = done.lock().unwrap();
        let worker = done.1.len();
        done.0.extend(out.into_iter().map(|(index, r)| (index, worker, r)));
        done.1.push(state);
    };
    std::thread::scope(|scope| {
        for _ in 1..workers {
            let spawned = std::thread::Builder::new()
                .name("ibex-compile".into())
                .stack_size(STACK)
                .spawn_scoped(scope, work);
            if spawned.is_err() {
                break;
            }
        }
        work();
    });
    let (mut results, states) = done.into_inner().unwrap();
    results.sort_unstable_by_key(|&(index, ..)| index);
    (results.into_iter().map(|(_, worker, r)| (worker, r)).collect(), states)
}
