// apply() on a function that is written right there.
(function (x) { console.log(x) }).apply(null, [5]); console.log("after");
