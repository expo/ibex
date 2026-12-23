use super::run_metered;

#[test]
fn private_brands_keep_their_semantics_and_fuel_after_the_first_instance() {
    let src = r#"
        class Base { #x = 1; #y; constructor(y) { this.#y = y; } get v() { return this.#x + ':' + this.#y; }
            static has(o) { return #x in o; } }
        class Sub extends Base { #x = 'sub'; get w() { return this.#x; } }
        class Give { constructor(o) { return o; } }
        class Stamp extends Give { #z = 9; static get(o) { return o.#z; } static has(o) { return #z in o; } }
        const out = new Set(), old = [];
        function attempt(f) { try { return f(); } catch (e) { return e.name; } }
        for (let i = 0; i < 40; i++) {
            const a = new Base('a'), b = new Sub('b');
            out.add([a.v, b.v, b.w, Base.has(b), Base.has({}), Object.getOwnPropertyNames(b).length].join());
            const dictionary = {};
            for (let j = 0; j < 80; j++) dictionary['k' + j] = j;
            delete dictionary.k3;
            const proto = { z: 1 }, child = Object.create(proto);
            const targets = [{ k: i }, Object.freeze({ q: 1 }), Object.preventExtensions({ q: 1 }), [1, 2],
                () => 1, dictionary, proto, { a: 1, b: 2, c: 3, d: 4, e: 5, f: 6, g: 7, h: 8, i: 9 }];
            out.add(targets.map(o => [Stamp.has(o), new Stamp(o) === o, Stamp.get(o), Stamp.has(o),
                attempt(() => new Stamp(o))].join()).join('/') + Stamp.has(child) + child.z);
            out.add(attempt(() => Stamp.get({})));
            old.push({ i });
        }
        for (let i = 0; i < 20000; i++) new Base(i);
        for (const o of old) new Stamp(o);
        for (let i = 0; i < 20000; i++) new Base(i);
        out.add(old.every((o, i) => Stamp.get(o) === 9 && o.i === i));
        globalThis.__out = [...out].join('|');
    "#;
    let row = "false,true,9,true,TypeError";
    let expected = format!(
        "1:a,1:b,sub,true,false,0|{}false1|TypeError|true",
        [row; 8].join("/")
    );
    let reference = run_metered(src, false, None);
    assert_eq!(reference.0, expected);
    for grant in [Some(1), Some(7)] {
        assert_eq!(run_metered(src, false, grant), reference);
    }
}

#[test]
fn private_brand_initialization_costs_the_same_under_gc_stress() {
    let src = r#"
        class Base { #x = 1; static has(o) { return #x in o; } }
        class Sub extends Base { #y = 2; get y() { return this.#y; } }
        let n = 0;
        for (let i = 0; i < 100; i++) { const s = new Sub(); n += s.y + Base.has(s) + Base.has({}); }
        globalThis.__out = String(n);
    "#;
    let reference = run_metered(src, true, None);
    assert_eq!(reference.0, "300");
    assert_eq!(run_metered(src, false, None), reference);
}
