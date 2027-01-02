function f(a, b) { return [this === undefined, a, b, new.target === undefined]; }
console.log(f(1), f.call(null, 1, 2), Reflect.construct(function () { return { t: new.target.name }; }, [], class Q {}).t);
