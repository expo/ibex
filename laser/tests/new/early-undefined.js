let f; const run = (a, b) => f(a, b);
try { run(1, 1); console.log('no error') } catch (e) { console.log('error') }
const o = JSON.parse('{"a":1}');
try { o.isArray(1); console.log('no error') } catch (e) { console.log('error') }
try { o.is(1, 1); console.log('no error') } catch (e) { console.log('error') }
try { o.call(1, 'a'); console.log('no error') } catch (e) { console.log('error') }
