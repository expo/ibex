// TextEncoder and TextDecoder, which show what their getters say
{ // As they are, in others, and as formats
	console.log(new TextEncoder()); console.log(new TextDecoder()); console.log([new TextEncoder()], { a: new TextDecoder("latin1", { fatal: true }) }, [[[[new TextDecoder(), new TextEncoder()]]]]); console.log("%o %O %s", new TextEncoder(), new TextEncoder(), new TextEncoder()); console.log("%O %s", new TextDecoder(), new TextDecoder());
	class E extends TextEncoder {} class D extends TextDecoder { x = 1; } console.log(new E(), new D()); console.table([new TextEncoder(), new TextDecoder()]); { const e = new TextEncoder(); e.more = 1; console.log(e, structuredClone(e)); }
}
