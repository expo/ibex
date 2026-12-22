//! @ref LLP 0037.000#95 — warm the same getter, then mutate each
//! dependency without replacing the getter. Count actual proof reuse.
use super::*;

#[test]
#[ignore = "links the diagnostic runtime and compares every budget"]
fn live_dependencies() {
    let dir = workspace("relative");
    fs::write(
        dir.join("main.mjs"),
        r#"
function exercise() {
    "use strict";
    function read(i) { return this[i < 0 ? this.length + i : i] }
    const choices = [read]
    function choose() {
        if (Array.isArray(this) || typeof this === "string") return choices[0]
    }
    const wrap = (key, select) => (flag, value, ...args) =>
        flag | 1 && value == null ? undefined : (select.call(value) ?? value[key]).apply(value, args)
    let fn = wrap("at", choose)
    class Cursor { get item() { return fn(0, this.values, -1) } }
    const c = new Cursor()
    const xs = c.values = [null,7,9]
    let result = 0
    for (let k = 0; k < 10; k++) result += c.item
    xs[2] = 5
    console.log("warm", result, c.item)
    choices[0] = function () { console.log("replacement"); return 17 }
    console.log("target", c.item)
    choices[0] = read
    read.apply = function () { console.log("apply"); return 13 }
    console.log("shadow", c.item)
    delete read.apply
    c.values = [null,23]
    console.log("owner", c.item)
    fn = function () { console.log("throw"); throw 41 }
    try { return c.item } catch (e) { return e }
}
console.log("caught", exercise())
function fail(a,b) { console.log("inside", a, b); throw 19 }
try { fail.apply(null, [7,9]) } catch (e) { console.log("pair", e) }
try { Reflect.apply(fail, null, []) } catch (e) { console.log("empty", e) }
"#,
    )
    .unwrap();
    let reference = compile(&dir, "empty");
    let mode = "props";
    assert_eq!(reference["ibcSha256"], compile(&dir, mode)["ibcSha256"]);
    if cfg!(all(target_vendor = "apple", target_arch = "aarch64"))
        || std::env::var_os("IBEX_AOT_IBEX4_RELATIVE").is_some()
    {
        let native = run(&dir, mode, false, None);
        assert!(
            native.summary["relative_hits"].as_u64().unwrap_or(0) > 0,
            "{:?} {}",
            native.result,
            native.summary
        );
        assert!(run(&dir, mode, true, None).summary["relative_hits"].is_null());
    }
    compare_budgets(&dir, &[mode], |log| {
        assert!(
            log.contains(
                "warm 90 5\nreplacement\ntarget 17\napply\nshadow 13\nowner 23\nthrow\ncaught 41\ninside 7 9\npair 19\ninside undefined undefined\nempty 19"
            ),
            "{log}"
        );
    });
    fs::remove_dir_all(dir).unwrap();
}
