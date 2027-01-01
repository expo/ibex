// A dictionary with a name that objects inherit, whose own value is undefined
const names = ['toString', 'valueOf', 'hasOwnProperty'], d = {}; d['x' + Math.floor(1)] = 1;
const show = () => console.log(typeof d.toString, typeof d.valueOf, typeof d.hasOwnProperty, names.map(k => typeof d[k]).join(), 'toString' in d, Object.keys(d).join());
show(); d.toString = undefined; d.valueOf = null; show(); delete d.toString; show(); d.toString = undefined; d.hasOwnProperty = undefined; show(); delete d.hasOwnProperty; d.valueOf = undefined; show();
