// process.env has no read traps outside Windows. It still behaves as an environment.
// @ref LLP 0019.003#3-built-in-identity-and-discovery — names follow the platform
import assert from 'node:assert';
import { Worker, SHARE_ENV } from 'node:worker_threads';

const env = process.env, throws = (f, code) => assert.throws(f, code ? { code } : TypeError);
env.EP_A = 'one';
assert.deepStrictEqual([env.EP_A, 'EP_A' in env, Object.hasOwn(env, 'EP_A'), Object.keys(env).includes('EP_A')], ['one', true, true, true]);
assert.deepStrictEqual(Object.getOwnPropertyDescriptor(env, 'EP_A'), { value: 'one', writable: true, enumerable: true, configurable: true });
if (process.platform !== 'win32') assert.deepStrictEqual([env.ep_a, 'ep_a' in env], [undefined, false]);
else assert.deepStrictEqual([env.ep_a, 'ep_a' in env], ['one', true]);
for (const [value, text] of [[1, '1'], [true, 'true'], ['', ''], ['a=b', 'a=b'], ['x\0y', 'x'], ['é', 'é']]) {
  env.EP_A = value;
  assert.strictEqual(env.EP_A, text);
  assert.strictEqual({ ...env }.EP_A, text);
}
env['EP_B\0tail'] = 'cut';
assert.strictEqual(env.EP_B, 'cut');
throws(() => { env.EP_A = Symbol('s'); });
throws(() => { env[Symbol('s')] = 'x'; });
throws(() => Object.defineProperty(env, 'EP_A', { value: 'x' }), 'ERR_INVALID_OBJECT_DEFINE_PROPERTY');
throws(() => Object.freeze(env));
assert.strictEqual(env[Symbol('s')], undefined);
assert.strictEqual(env.EP_NONE, undefined);
assert.strictEqual(typeof env.hasOwnProperty, 'function');
env.toString = 'shadow';
assert.strictEqual(env.toString, 'shadow');
assert(delete env.toString && delete env.EP_A && delete env.EP_NONE);
assert.strictEqual(typeof env.toString, 'function');
assert.strictEqual('EP_A' in env, false);
const child = Object.create(env);
child.EP_CHILD = 'c';
assert.strictEqual(env.EP_CHILD ?? child.EP_CHILD, 'c');

// Sharing the environment installs its own traps on the same object.
env.EP_SHARED = 'before';
const worker = new Worker(`process.env.EP_SHARED += '+worker'; process.env.EP_NEW = 'n'; delete process.env.EP_B;`, { eval: true, env: SHARE_ENV });
await new Promise((resolve, reject) => worker.on('exit', resolve).on('error', reject));
assert.deepStrictEqual([env.EP_SHARED, env.EP_NEW, env.EP_B, 'EP_NEW' in env, Object.keys(env).includes('EP_NEW')], ['before+worker', 'n', undefined, true, true]);
console.log('ok');
