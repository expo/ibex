import assert from 'node:assert/strict';
import { inspect } from 'node:util';

// Date with own properties, symbols, hidden fields, subclasses, null prototype, cycles, colors, and depth
class SubDate extends Date {}
const dExtra = Object.assign(new Date(0), { extra: 1 });
assert.equal(inspect(dExtra), '1970-01-01T00:00:00.000Z { extra: 1 }');
assert.equal(inspect({ d: dExtra }), '{ d: 1970-01-01T00:00:00.000Z { extra: 1 } }');
assert.equal(inspect(Object.assign(new Date(NaN), { extra: 1 })), 'Invalid Date { extra: 1 }');
assert.equal(inspect(Object.assign(new SubDate(0), { extra: 1 })), 'SubDate 1970-01-01T00:00:00.000Z { extra: 1 }');
const dNull = Object.setPrototypeOf(new Date(0), null);
assert.equal(inspect(dNull), '[Date: null prototype] 1970-01-01T00:00:00.000Z');
assert.equal(inspect({ d: dNull }), '{ d: [Date: null prototype] 1970-01-01T00:00:00.000Z }');
dNull.extra = 1;
assert.equal(inspect(dNull), '[Date: null prototype] 1970-01-01T00:00:00.000Z { extra: 1 }');
const dSym = new Date(0);
dSym.a = 1;
dSym[Symbol('s')] = 2;
Object.defineProperty(dSym, 'h', { value: 3, enumerable: false });
assert.equal(inspect(dSym), '1970-01-01T00:00:00.000Z { a: 1, Symbol(s): 2 }');
assert.equal(inspect(dSym, { showHidden: true }), '1970-01-01T00:00:00.000Z { a: 1, [h]: 3, Symbol(s): 2 }');
const dCirc = new Date(0);
dCirc.self = dCirc;
assert.equal(inspect(dCirc), '<ref *1> 1970-01-01T00:00:00.000Z { self: [Circular *1] }');
assert.equal(inspect(dExtra, { colors: true }), '1970-01-01T00:00:00.000Z { extra: \x1b[33m1\x1b[39m }');
assert.equal(inspect(new Date(0), { colors: true }), '\x1b[35m1970-01-01T00:00:00.000Z\x1b[39m');
assert.equal(inspect(new SubDate(0), { colors: true }), '\x1b[35mSubDate 1970-01-01T00:00:00.000Z\x1b[39m');
assert.equal(inspect({ d: dExtra }, { depth: 0 }), '{ d: [Date] }');
assert.equal(inspect({ d: new Date(0) }, { depth: 0 }), '{ d: 1970-01-01T00:00:00.000Z }');

// RegExp with own properties, subclasses, null prototype, cycles, showHidden, and depth
class SubRegExp extends RegExp {}
const rExtra = Object.assign(/x/g, { extra: 1 });
assert.equal(inspect(rExtra), '/x/g { extra: 1 }');
assert.equal(inspect(Object.assign(new SubRegExp('x', 'g'), { extra: 1 })), 'SubRegExp /x/g { extra: 1 }');
const rNull = Object.setPrototypeOf(/x/g, null);
assert.equal(inspect(rNull), '[RegExp: null prototype] /x/g');
rNull.extra = 1;
assert.equal(inspect(rNull), '[RegExp: null prototype] /x/g { extra: 1 }');
const rLast = /x/g;
rLast.lastIndex = 5;
assert.equal(inspect(rLast), '/x/g');
assert.equal(inspect(rLast, { showHidden: true }), '/x/g { [lastIndex]: 5 }');
const rCirc = /x/g;
rCirc.self = rCirc;
assert.equal(inspect(rCirc), '<ref *1> /x/g { self: [Circular *1] }');
assert.equal(inspect({ r: rExtra }, { depth: 0 }), '{ r: /x/g }');

// TypedArray and Buffer with own properties, symbols, subclasses, null prototype, detachment, cycles, and options
class SubU8 extends Uint8Array {}
const uExtra = Object.assign(new Uint8Array([1, 2]), { extra: 1 });
assert.equal(inspect(uExtra), 'Uint8Array(2) [ 1, 2, extra: 1 ]');
assert.equal(inspect(Object.assign(new Uint8Array(0), { extra: 1 })), 'Uint8Array(0) [ extra: 1 ]');
assert.equal(inspect(Object.assign(new Int32Array([10, 20]), { extra: 1 })), 'Int32Array(2) [ 10, 20, extra: 1 ]');
assert.equal(inspect(Object.assign(new BigInt64Array([1n, -2n]), { extra: 1 })), 'BigInt64Array(2) [ 1n, -2n, extra: 1 ]');
assert.equal(inspect(Object.assign(new SubU8([1, 2]), { extra: 1 })), 'SubU8(2) [Uint8Array] [ 1, 2, extra: 1 ]');
assert.equal(inspect(Object.assign(Object.setPrototypeOf(new Uint8Array([1, 2]), null), { extra: 1 })), '[Uint8Array(2): null prototype] [ 1, 2, extra: 1 ]');
const uSym = new Uint8Array([1, 2]);
uSym[Symbol('s')] = 9;
assert.equal(inspect(uSym), 'Uint8Array(2) [ 1, 2, Symbol(s): 9 ]');
const uCirc = new Uint8Array([1, 2]);
uCirc.self = uCirc;
assert.equal(inspect(uCirc), '<ref *1> Uint8Array(2) [ 1, 2, self: [Circular *1] ]');
const uLong = Object.assign(new Uint8Array([1, 2, 3, 4, 5]), { extra: 9 });
assert.equal(inspect(uLong, { maxArrayLength: 2 }), 'Uint8Array(5) [ 1, 2, ... 3 more items, extra: 9 ]');
assert.equal(inspect(Object.assign(new Uint8Array([1, 2]), { big: 10000 }), { numericSeparator: true }), 'Uint8Array(2) [ 1, 2, big: 10_000 ]');
assert.equal(inspect(uExtra, { colors: true }), 'Uint8Array(2) [ \x1b[33m1\x1b[39m, \x1b[33m2\x1b[39m, extra: \x1b[33m1\x1b[39m ]');
assert.equal(inspect({ u: uExtra }, { depth: 0 }), '{ u: [Uint8Array] }');
const uSorted = Object.assign(new Uint8Array([3, 1, 2]), { b: 2, a: 1 });
assert.equal(inspect(uSorted, { sorted: true }), 'Uint8Array(3) [ 3, 1, 2, a: 1, b: 2 ]');
const uDet = new Uint8Array(new ArrayBuffer(2));
uDet.extra = 1;
uDet.buffer.transfer();
assert.equal(inspect(uDet), 'Uint8Array(0) [ extra: 1 ]');
const bSym = Buffer.from([1, 2]);
bSym[Symbol('s')] = 9;
assert.equal(inspect(bSym), '<Buffer 01 02, Symbol(s): 9>');

// Error instances with manually assigned .stack strings, extra properties, cause, symbols, cycles, and nesting
const eFrames = new Error('m');
eFrames.stack = 'Error: m\n    at foo (a.js:1:1)\n    at bar (b.js:2:2)';
assert.equal(inspect(eFrames), 'Error: m\n    at foo (a.js:1:1)\n    at bar (b.js:2:2)');

const eCustom = new Error('m');
eCustom.stack = 'Custom\n    at foo:1:1';
assert.equal(inspect(eCustom), 'Custom\n    at foo:1:1');

const eCode = new Error('m');
eCode.stack = 'Error: m\n    at foo (a.js:1:1)';
eCode.code = 'E_FAIL';
assert.equal(inspect(eCode), "Error: m\n    at foo (a.js:1:1) {\n  code: 'E_FAIL'\n}");
assert.equal(inspect({ e: eCode }), "{\n  e: Error: m\n      at foo (a.js:1:1) {\n    code: 'E_FAIL'\n  }\n}");
assert.equal(inspect({ e: eCode }, { depth: 0 }), '{ e: [Error] }');

const eRange = new RangeError('r');
eRange.stack = 'RangeError: r\n    at f:1:1';
eRange.code = 'R';
assert.equal(inspect({ e: eRange }, { depth: 0 }), '{ e: [RangeError] }');

class MyErr extends Error {}
const eSub = new MyErr('s');
eSub.stack = 'Error: s\n    at f:1:1';
eSub.code = 'S';
assert.equal(inspect({ e: eSub }, { depth: 0 }), '{ e: [MyErr] }');

const eDel = new Error('m');
delete eDel.stack;
eDel.stack = 'Error: m\n    at foo:1:1';
assert.equal(inspect(eDel), 'Error: m\n    at foo:1:1');
eDel.code = 'X';
assert.equal(inspect(eDel), "Error: m\n    at foo:1:1 {\n  code: 'X'\n}");

const eBraces = new Error('{x}');
eBraces.stack = 'Error: {x}\n    at foo:1:1';
assert.equal(inspect(eBraces), 'Error: {x}\n    at foo:1:1');

const eCirc = new Error('m');
eCirc.stack = 'Error: m\n    at foo:1:1';
eCirc.self = eCirc;
assert.equal(inspect(eCirc), '<ref *1> Error: m\n    at foo:1:1 {\n  self: [Circular *1]\n}');

const eCause = new Error('m', { cause: 1 });
eCause.stack = 'Error: m\n    at foo:1:1';
assert.equal(inspect(eCause), 'Error: m\n    at foo:1:1 {\n  [cause]: 1\n}');

const eSym = new Error('m');
eSym.stack = 'Error: m\n    at foo:1:1';
eSym[Symbol('s')] = 7;
assert.equal(inspect(eSym), 'Error: m\n    at foo:1:1 {\n  Symbol(s): 7\n}');

const eObj = Object.create(Error.prototype);
Object.defineProperty(eObj, 'message', { value: 'm', enumerable: false });
Error.captureStackTrace(eObj);
eObj.stack = 'Error: m\n    at bar:2:2';
assert.equal(inspect(eObj), 'Error: m\n    at bar:2:2');

// Assigning a non-string through the stack setter clears the cached string association
const eNonStr = new Error('m');
eNonStr.stack = 'Error: m\n    at old:1:1';
eNonStr.stack = 42;
assert.ok(!inspect(eNonStr).includes('at old:1:1'));

// Custom error setting own this.name / enumerable class field message does not collapse past depth
class NamedErr extends Error {
  constructor(m) { super(m); this.name = 'NamedErr'; }
}
const eNamed = new NamedErr('keep me');
eNamed.stack = 'NamedErr: keep me\n    at f:1:1';
assert.equal(inspect(eNamed), 'NamedErr: keep me\n    at f:1:1');
assert.match(inspect({ a: { b: { c: eNamed } } }), /c: NamedErr: keep me\n\s+at f:1:1/);

const eDiffName = new Error('m');
eDiffName.name = 'Diff';
eDiffName.stack = 'Custom\n    at f:1:1';
assert.equal(inspect(eDiffName), "Custom\n    at f:1:1 {\n  name: 'Diff'\n}");

class FieldMsgErr extends Error { message = 'fld'; }
const eFieldMsg = new FieldMsgErr();
eFieldMsg.stack = 'FieldMsgErr: fld\n    at f:1:1';
assert.equal(inspect(eFieldMsg), 'FieldMsgErr: fld\n    at f:1:1');

// Non-native Error.prototype object with data-property stack containing `{` and extra field
const eProto = Object.create(Error.prototype);
Object.defineProperty(eProto, 'message', { value: 'm' });
Object.defineProperty(eProto, 'stack', { value: 'Error: m {a}\n    at f:1:1' });
assert.equal(inspect(eProto), 'Error: m {a}\n    at f:1:1');
eProto.x = 1;
assert.equal(inspect(eProto), 'Error: m {a}\n    at f:1:1 {\n  x: 1\n}');

// Function-style error with enumerable message + stack prints its stack (not as a record)
function FnErr(m) { this.name = 'FnErr'; this.message = m; this.stack = 'FnErr: ' + m + '\n    at f:1:1'; }
FnErr.prototype = Object.create(Error.prototype);
FnErr.prototype.constructor = FnErr;
assert.equal(inspect(new FnErr('boom')), 'FnErr: boom\n    at f:1:1');
assert.equal(inspect({ e: new FnErr('boom') }), '{\n  e: FnErr: boom\n      at f:1:1\n}');
const fnErrCode = new FnErr('boom');
fnErrCode.code = 'E1';
assert.equal(inspect(fnErrCode), "FnErr: boom\n    at f:1:1 {\n  code: 'E1'\n}");
const eNonEnumStack = Object.create(Error.prototype);
eNonEnumStack.message = 'm';
Object.defineProperty(eNonEnumStack, 'stack', { value: 'Error: m\n    at f:1:1', enumerable: false });
assert.equal(inspect(eNonEnumStack), 'Error: m\n    at f:1:1');

// AggregateError [errors] (only when array), [error]/[suppressed], [cause] after symbols,
// null-prototype Error & TypeError, and DOMException
const ae = new AggregateError(['a'], 'agg', { cause: 5 });
ae.stack = 'AggregateError: agg\n    at f:1:1';
ae[Symbol('q')] = 1;
ae.x = 2;
assert.equal(inspect(ae), "AggregateError: agg\n    at f:1:1 {\n  x: 2,\n  Symbol(q): 1,\n  [cause]: 5,\n  [errors]: [ 'a' ]\n}");

const eNonArrErrors = new Error('m');
eNonArrErrors.stack = 'Error: m\n    at f:1:1';
Object.defineProperty(eNonArrErrors, 'errors', { value: 'not-array', enumerable: false });
assert.equal(inspect(eNonArrErrors), 'Error: m\n    at f:1:1');

const eSuppressed = new Error('m');
eSuppressed.stack = 'Error: m\n    at f:1:1';
Object.defineProperty(eSuppressed, 'error', { value: 'a', enumerable: false });
Object.defineProperty(eSuppressed, 'suppressed', { value: 'b', enumerable: false });
assert.equal(inspect(eSuppressed), "Error: m\n    at f:1:1 {\n  [error]: 'a',\n  [suppressed]: 'b'\n}");
if (typeof SuppressedError === 'function') {
  const se = new SuppressedError('a', 'b', 'm');
  se.stack = 'SuppressedError: m\n    at f:1:1';
  assert.equal(inspect(se), "SuppressedError: m\n    at f:1:1 {\n  [error]: 'a',\n  [suppressed]: 'b'\n}");
}

const eNull = Object.setPrototypeOf(new Error('m'), null);
eNull.stack = 'Error: m\n    at f:1:1';
assert.equal(inspect(eNull), '[Error: null prototype]: m\n    at f:1:1');

const teNull = new TypeError('m');
teNull.stack = 'TypeError: m\n    at f:1:1';
Object.setPrototypeOf(teNull, null);
assert.equal(inspect(teNull), '[TypeError: null prototype]: m\n    at f:1:1');
teNull.x = 1;
assert.equal(inspect({ e: teNull }, { depth: 0 }), '{ e: [TypeError: null prototype] }');

const domErr = new DOMException('m', 'AbortError');
assert.equal(domErr.code, 20);
assert.ok(!inspect(domErr).includes('code: 20'));
assert.ok(!inspect({ a: { b: { c: AbortSignal.abort().reason } } }).includes('[DOMException]'));

// Built-in Error subclass showHidden does not include inherited [name]
assert.ok(!inspect(new TypeError('t'), { showHidden: true }).includes("[name]: 'TypeError'"));

// TypedArray multiline grouping, breakLength edge cases, compact modes, Float -0, empty past depth, Buffer showHidden
const u24 = inspect(new Uint8Array(24));
assert.ok(u24.split('\n').length >= 4 && u24.split('\n').length <= 6, u24);
assert.equal(inspect(new Uint8Array(24), { compact: false }).split('\n').length, 26);
assert.equal(inspect(new Uint8Array(24), { compact: 0 }).split('\n').length, 26);
assert.equal(inspect(new Uint8Array(24), { compact: 1 }).split('\n').length, 8);
assert.equal(inspect(new Uint8Array(6), { breakLength: 10 }).split('\n').length, 8);
assert.equal(inspect(new Uint8Array(3), { breakLength: undefined }), 'Uint8Array(3) [ 0, 0, 0 ]');
assert.equal(inspect(new Uint8Array(3), { breakLength: NaN }), 'Uint8Array(3) [ 0, 0, 0 ]');
const u32 = inspect(new Uint8Array(32).fill(200));
assert.ok(Math.max(...u32.split('\n').map(l => l.length)) <= 80, u32);
assert.equal(inspect(new Float64Array([-0, 1.5])), 'Float64Array(2) [ -0, 1.5 ]');
assert.equal(inspect({ a: { b: { c: new Uint8Array(0) } } }), '{ a: { b: { c: Uint8Array(0) [] } } }');
assert.equal(inspect(new Uint8Array(0), { showHidden: true, depth: -1 }), '[Uint8Array]');

const bHid = Buffer.from([1]);
Object.defineProperty(bHid, 'h', { value: 1, enumerable: false });
Object.defineProperty(bHid, Symbol('h'), { value: 1, enumerable: false });
assert.equal(inspect(bHid, { showHidden: true }), '<Buffer 01, h: 1, Symbol(h): 1>');

// Plain-tree fast path and descriptor walk must agree across options
for (const val of [new Date(0), { d: new Date(0) }, new Map([[1, new Date(0)]]), dExtra, { d: dExtra }, dNull, rExtra, uExtra, eCode]) {
  for (const opt of [{}, { depth: 0 }, { colors: true }]) {
    assert.equal(inspect(val, opt), inspect(val, { ...opt, getters: true }));
  }
}

console.log('ok');
