//! `Intl.Collator` and `localeCompare`, with a collator of the host and with the ICU4X data.
#![cfg(feature = "intl")]

use ibex_compile::{CompileOptions, compile_source};
use ibex_vm::host::{Collate, HostCollation, HostLocale};
use ibex_vm::{HostEnv, Vm, VmConfig, VmError, restore_snapshot, save_snapshot};
use std::cmp::Ordering;
use std::sync::{Arc, Mutex};

const PRELUDE: &str = r#"
const attempt = f => { try { return f(); } catch (e) { return e.name; } };
const show = (...values) => { globalThis.out = values.join("|"); };
"#;

fn config(collation: Option<HostCollation>) -> VmConfig {
    VmConfig {
        host_env: HostEnv { collation, ..HostEnv::default() },
        ..VmConfig::default()
    }
}

/// Run a script and return what it gave to `show`.
fn run(vm: &mut Vm, script: &str) -> String {
    let source = format!("{PRELUDE}{script}");
    let ibc = compile_source(&source, &CompileOptions::default()).unwrap();
    vm.run_module(ibc).unwrap();
    let out = vm.get_global("out");
    vm.format_value(out)
}

type Log = Arc<Mutex<Vec<String>>>;

/// Compares by the last UTF-16 unit, which no real collator does.
struct LastUnit(Log);

impl Collate for LastUnit {
    fn compare(&self, left: &[u16], right: &[u16]) -> Ordering {
        self.0.lock().unwrap().push("compare".into());
        left.last().cmp(&right.last())
    }
}

/// A host that has no collator for Welsh, and a log of its calls.
fn host() -> (HostCollation, Log) {
    let log = Log::default();
    let calls = log.clone();
    let collation = HostCollation::new(move |options| {
        calls.lock().unwrap().push(options.to_cache_key());
        let known = options.language_tag() != "cy";
        known.then(|| Box::new(LastUnit(calls.clone())) as Box<dyn Collate>)
    });
    (collation, log)
}

fn take(log: &Log) -> String {
    std::mem::take(&mut *log.lock().unwrap()).join(" ")
}

#[test]
fn the_host_compares_what_ascii_order_cannot() {
    let (collation, log) = host();
    let mut vm = Vm::new(config(Some(collation))).unwrap();
    vm.heap.gc_stress = true;
    let out = run(
        &mut vm,
        r#"
const de = new Intl.Collator("de-AT", { collation: "phonebk", numeric: true, sensitivity: "base" });
show(de.compare("éb", "éa"), de.compare("éa", "éb"), de.compare("xéa", "yéa"), de.compare("é", "é"));
"#,
    );
    assert_eq!(out, "1|-1|0|0");
    assert_eq!(take(&log), "de-AT|false|base|false|phonebk|true|false compare compare compare");

    // The engine compares ASCII text itself. A two-byte string goes to the host.
    let out = run(
        &mut vm,
        r#"
show("ab".localeCompare("aB"), "B".localeCompare("a"), "a-c".localeCompare("ab"), "b".localeCompare("ał"),
     "ab".localeCompare("aB", "en", { sensitivity: "accent" }));
"#,
    );
    assert_eq!(out, "-1|1|-1|-1|0");
    assert_eq!(
        take(&log),
        "en-US|false|variant|false||false|false compare en|false|accent|false||false|false"
    );

    // Without a collator, the order is the order of the UTF-16 units.
    let out = run(&mut vm, r#"show("a".localeCompare("B", "cy"), "é".localeCompare("z", "cy"));"#);
    assert_eq!(out, "1|1");
    assert_eq!(take(&log), "cy|false|variant|false||false|false");
}

#[test]
fn collators_are_bounded_and_survive_a_snapshot() {
    let (collation, log) = host();
    let mut vm = Vm::new(config(Some(collation.clone()))).unwrap();
    run(
        &mut vm,
        r#"
globalThis.saved = new Intl.Collator("sv");
globalThis.compare = saved.compare;
for (let i = 0; i < 100; i++) {
    const region = String.fromCharCode(65 + i % 26, 65 + i / 26);
    "é".localeCompare("è", "en-" + region);
}
show("");
"#,
    );
    assert_eq!(vm.intl_cache_len()[4], 64);
    take(&log);

    let snapshot = save_snapshot(&mut vm).unwrap();
    let mut restored = restore_snapshot(&snapshot, config(Some(collation))).unwrap();
    assert_eq!(restored.intl_cache_len(), [0; 5]);
    let out = run(
        &mut restored,
        r#"show(compare("éa", "éb"), saved.compare === compare, saved.resolvedOptions().locale);"#,
    );
    assert_eq!(out, "-1|true|sv");
    assert_eq!(take(&log), "sv|false|variant|false||false|false compare");
}

#[test]
fn locale_compare_follows_the_default_locale() {
    let (collation, log) = host();
    let locale = Arc::new(Mutex::new("de"));
    let current = locale.clone();
    let mut cfg = config(Some(collation));
    cfg.host_env.locale = Some(HostLocale::new(move || {
        Some(current.lock().unwrap().to_string())
    }));
    let mut vm = Vm::new(cfg).unwrap();
    // `xx` has no data, so it uses the default locale too.
    let script = r#"
"é".localeCompare("è"); "é".localeCompare("è");
"é".localeCompare("è", "xx"); "é".localeCompare("è", "xx");
show("");
"#;
    for tag in ["de", "pl"] {
        *locale.lock().unwrap() = tag;
        run(&mut vm, script);
        assert_eq!(
            take(&log),
            format!("{tag}|false|variant|false||false|false compare compare compare compare")
        );
    }
}

/// A collator is slow and needs memory outside the heap, but ASCII text does not get to it.
#[test]
fn long_texts_use_fuel_and_have_a_limit() {
    let (collation, log) = host();
    let cfg = VmConfig { max_heap_bytes: 4 << 20, ..config(Some(collation)) };
    let mut vm = Vm::new(cfg).unwrap();
    let mut compare = |first: &str, len: usize| {
        let before = vm.fuel_spent();
        let script = format!(
            r#"const text = "a".repeat({len}); show(("{first}" + text).localeCompare("b" + text));"#
        );
        let source = format!("{PRELUDE}{script}");
        let ibc = compile_source(&source, &CompileOptions::default()).unwrap();
        let result = vm.run_module(ibc).map(drop);
        (result, vm.fuel_spent() - before)
    };
    let (result, short) = compare("é", 1);
    result.unwrap();
    let (result, long) = compare("é", 499);
    result.unwrap();
    assert!((62..80).contains(&(long - short)), "{short} {long}");
    compare("a", 250_000).0.unwrap();
    assert_eq!(take(&log), "en-US|false|variant|false||false|false compare compare");
    let (result, _) = compare("é", 250_000);
    assert!(matches!(result, Err(VmError::OutOfMemory)), "{result:?}");
    assert_eq!(take(&log), "");
}

/// A platform can need quadratic time for a long run of marks.
#[test]
fn the_host_gets_no_long_run_of_marks() {
    struct Runs(Log);
    impl Collate for Runs {
        fn compare(&self, left: &[u16], right: &[u16]) -> Ordering {
            for text in [left, right] {
                let runs: Vec<_> = text.split(|&unit| unit == 0x34F).map(<[u16]>::len).collect();
                self.0.lock().unwrap().push(format!("{runs:?}"));
            }
            Ordering::Less
        }
    }
    let log = Log::default();
    let runs = log.clone();
    let collation = HostCollation::new(move |_| Some(Box::new(Runs(runs.clone()))));
    let mut vm = Vm::new(config(Some(collation))).unwrap();
    let out = run(
        &mut vm,
        r#"
const marks = n => "\u0301\u0323".repeat(n / 2);
show(("é" + marks(256)).localeCompare("é" + marks(256) + "é" + marks(256)),
     ("é" + marks(600) + "é").localeCompare("\u{1E8D0}".repeat(300)));
"#,
    );
    assert_eq!(out, "-1|-1");
    assert_eq!(take(&log), "[257] [514] [257, 256, 89] [512, 88]");
}

/// The shortcuts of the interpreter compare the UTF-16 units, so they need to know the current host.
#[test]
fn shortcuts_follow_the_collation_of_the_host() {
    let script = r#"
const orders = new Set();
for (let i = 0; i < 100; i++) orders.add("b".localeCompare("C") + "," + ["é", "C", "b"].sort((x, y) => x.localeCompare(y)));
show(...orders);
"#;
    let (sorted, units) = ("-1,b,C,é", "1,C,b,é");
    let without = if cfg!(feature = "collator-data") { sorted } else { units };

    let mut vm = Vm::new(config(None)).unwrap();
    let template = vm.capture_realm_template().unwrap();
    assert_eq!(run(&mut vm, script), without);
    vm.set_host_collation(Some(host().0));
    assert_eq!(run(&mut vm, script), sorted);
    vm.set_host_collation(None);
    assert_eq!(run(&mut vm, script), without);

    let mut vm = Vm::from_template(&template, config(Some(host().0))).unwrap();
    assert_eq!(run(&mut vm, script), sorted);
}

#[cfg(not(feature = "collator-data"))]
#[test]
fn there_is_no_collator_without_data() {
    let mut vm = Vm::new(config(None)).unwrap();
    let out = run(
        &mut vm,
        r#"show(typeof Intl.Collator, "a".localeCompare("B"), "é".localeCompare("z", "de"), "a".localeCompare("a"),
     "a".localeCompare({ toString: () => "b" }), attempt(() => "".localeCompare.call(null, "")), "".localeCompare.length);"#,
    );
    assert_eq!(out, "undefined|1|1|0|-1|TypeError|1");
}

/// The expected values are those of Node 26.
#[cfg(feature = "collator-data")]
#[test]
fn the_api_is_that_of_ecma_402() {
    let mut vm = Vm::new(config(None)).unwrap();
    vm.heap.gc_stress = true;
    let out = run(
        &mut vm,
        r#"
const { Collator } = Intl, { prototype } = Collator, c = new Collator("en");
const get = Object.getOwnPropertyDescriptor(prototype, "compare").get;
class Named extends Collator { sort(list) { return list.sort(this.compare).join(""); } }
show(
    [Collator.length, Collator.name, get.name, c.compare.length, c.compare.name === "", c.compare === c.compare],
    [prototype[Symbol.toStringTag], Object.keys(prototype).length, Reflect.ownKeys(c).length],
    Collator("de") instanceof Collator,
    new Named("sv").sort(["z", "ä", "a"]) + new Named("de").sort(["z", "ä", "a"]),
    [c.compare(), c.compare("a"), c.compare(1, "1"), c.compare({ toString: () => "b" }, "a")],
    Collator.supportedLocalesOf(["de", "xx", "pl"]),
    attempt(() => new c.compare("a", "b")),
    attempt(() => get.call(Object.create(c))),
    attempt(() => get.call(new Intl.NumberFormat("en"))),
    attempt(() => prototype.resolvedOptions.call({})),
    attempt(() => c.compare(Symbol(), "a")),
    attempt(() => c.compare("a", { toString() { throw new EvalError(); } })),
);
"#,
    );
    assert_eq!(
        out,
        "0,Collator,get compare,2,true,true|Intl.Collator,0,0|true|azäaäz|0,-1,0,1|de,pl\
         |TypeError|TypeError|TypeError|TypeError|TypeError|EvalError"
    );
}

#[cfg(feature = "collator-data")]
#[test]
fn options_select_the_order() {
    let mut vm = Vm::new(config(None)).unwrap();
    vm.heap.gc_stress = true;
    let out = run(
        &mut vm,
        r#"
const resolved = (locale, options) => Object.values(new Intl.Collator(locale, options).resolvedOptions()).join();
const error = (locale, options) => attempt(() => { new Intl.Collator(locale, options); return "ok"; });
const reads = [];
const names = ["usage", "localeMatcher", "collation", "numeric", "caseFirst", "sensitivity", "ignorePunctuation"];
const options = {};
for (const name of names) Object.defineProperty(options, name, { get() { reads.push(name); } });
new Intl.Collator("en", options);
show(
    reads.join() === names.join(),
    Object.keys(new Intl.Collator("en").resolvedOptions()),
    resolved("de-u-co-phonebk-kn", { caseFirst: "upper", ignorePunctuation: 1 }),
    resolved("en", { usage: "search", sensitivity: "base", collation: "phonebk" }),
    error("en", null), error("e_n"), error("en", { usage: "x" }), error("en", { localeMatcher: "x" }),
    error("en", { collation: "a" }), error("en", { caseFirst: "x" }), error("en", { sensitivity: "x" }), error("en", 5),
    error("en", { collation: "a", get numeric() { throw new EvalError(); } }),
);
"#,
    );
    assert_eq!(
        out,
        "true|locale,usage,sensitivity,ignorePunctuation,collation,numeric,caseFirst\
         |de-u-co-phonebk-kn,sort,variant,true,phonebk,true,upper|en,search,base,false,default,false,false\
         |TypeError|RangeError|RangeError|RangeError|RangeError|RangeError|RangeError|ok|RangeError"
    );
}

#[cfg(feature = "collator-data")]
#[test]
fn locale_compare_uses_the_collator() {
    let mut vm = Vm::new(config(None)).unwrap();
    vm.heap.gc_stress = true;
    let out = run(
        &mut vm,
        r#"
const compare = "".localeCompare, reads = [];
const read = (name, value) => { reads.push(name); return value; };
compare.call(
    { toString: () => read("this", "a") },
    { toString: () => read("that", "b") },
    { get length() { return read("locales", 0); } },
    { get usage() { return read("usage"); } },
);
show(
    ["żaba", "Zebra", "łoś", "lody", "źrebię", "zebra"].sort((a, b) => a.localeCompare(b, "pl")),
    ["a".localeCompare("B"), "a".localeCompare("A"), "ä".localeCompare("z", "de"), "ä".localeCompare("z", "sv")],
    ["é".localeCompare("e\u0301"), "a2".localeCompare("a10", undefined, { numeric: true }), "".localeCompare("a")],
    // Lone surrogates do not stop the comparison.
    ["\ud800a".localeCompare("\ud800b"), "\ud800".localeCompare("\ud800")],
    ["a".localeCompare(), "undefined".localeCompare(), compare.call(5, "5")],
    reads,
    attempt(() => compare.call(null, "a")), attempt(() => compare.call("a", Symbol())),
    attempt(() => "a".localeCompare("a", "e_n")), attempt(() => "a".localeCompare("a", "en", { usage: "x" })),
);
"#,
    );
    assert_eq!(
        out,
        "lody,łoś,zebra,Zebra,źrebię,żaba|-1,-1,-1,1|0,-1,-1|-1,0|-1,0,0|this,that,locales,usage\
         |TypeError|TypeError|RangeError|RangeError"
    );
}
