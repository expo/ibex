// Warm up methods before changing their targets, prototypes and builtins.
var log = [];
function inherits(base) { function I() {} I.prototype = base.prototype; this.prototype = new I(); this.base = base; }
function Box() { this.items = new Array(); }
Box.prototype.add = function (x) { this.items.push(x); };
Box.prototype.take = function () { return this.items.pop(); };
Box.prototype.size = function () { return this.items.length; };
function Level(n) { this.rank = n; }
Level.prototype.get = function () { return this.rank; };
Level.HIGH = new Level(9); Level.LOW = new Level(1);
Level.above = function (a, b) { return a.rank > b.rank; };
Level.top = function (a, b) { return this.above(a, b) ? a : b; };
function Shape(tag) { this.tag = tag; }
Shape.prototype.area = function () { return 0; };
Shape.prototype.twice = function () { return this.area() * 2; };
Shape.prototype.grow = function (k) { this.tag = this.tag + k; };
function Square(tag, s) { Square.base.call(this, tag); this.s = s; this.ready(); }
inherits.call(Square, Shape);
Square.prototype.area = function () { return this.s * this.s; };
Square.prototype.ready = function () { this.s = this.s + 0; };
Square.prototype.grow = function (k) { Square.base.prototype.grow.call(this, k); this.s = this.s + k; };
function Strip(tag, s) { Strip.base.call(this, tag); this.s = s; this.ready(); }
inherits.call(Strip, Shape);
Strip.prototype.area = function () { return this.s; };
Strip.prototype.ready = function () { this.s = this.s - 0; };
function Run() { this.total = 0; }
Run.prototype.go = function (n) {
  var box = new Box(), sum = 0;
  for (var i = 0; i < n; i++) { if (i & 1) box.add(new Square(i, 3)); else box.add(new Strip(i, 5)); }
  for (var j = 0; j < n; j++) {
    var s = box.take();
    s.grow(1);
    sum = sum + s.twice() + s.tag;
    if (Level.above(Level.HIGH, Level.LOW)) sum = sum + Level.top(Level.LOW, Level.HIGH).rank;
  }
  this.total = this.total + sum;
  return sum + box.size();
};
// Instances of one class with different inline capacities must not be taken for another class.
function A(v) { this.x = v; this.y = 0; }
function B(v) { this.x = v; this.y = 0; }
A.prototype.name = function () { return 1; };
B.prototype.name = function () { return 2; };
A.prototype.other = function () { return 10; };
B.prototype.other = function () { return 20; };
function Sum() { this.n = 0; }
Sum.prototype.all = function (a) { var s = 0; for (var i = 0; i < a.length; i++) { var o = a[i]; s = s + o.name(); s = s + o.other(); } return s; };
var run = new Run();
// Longer than the build-time run, so that run sees none of the changes below.
for (var w = 0; w < 20000; w++) run.go(20);
function section(name, change, undo) {
  for (var i = 0; i < 12; i++) run.go(20);
  var before = run.go(6);
  change();
  var during = [run.go(6), run.go(6)];
  if (undo) undo();
  log.push(name + " " + before + " " + during.join(",") + " " + run.go(6));
}
section("nothing", function () {});
var twice = Shape.prototype.twice;
section("inherited method replaced", function () { Shape.prototype.twice = function () { return 1000; }; }, function () { Shape.prototype.twice = twice; });
section("inherited method shadowed", function () { Square.prototype.twice = function () { return 500; }; }, function () { delete Square.prototype.twice; });
section("shadowed by an accessor", function () { Object.defineProperty(Strip.prototype, "twice", { get: function () { return function () { return 70; }; }, configurable: true }); }, function () { delete Strip.prototype.twice; });
var push = Array.prototype.push, pop = Array.prototype.pop;
section("push replaced", function () { Array.prototype.push = function (x) { this[this.length] = x; log.length; return 0; }; }, function () { Array.prototype.push = push; });
section("pop replaced", function () { Array.prototype.pop = function () { var x = pop.call(this); x.grow(10); return x; }; }, function () { Array.prototype.pop = pop; });
var grow = Shape.prototype.grow;
section("base method reached through call replaced", function () { Shape.prototype.grow = function (k) { this.tag = -k; }; }, function () { Shape.prototype.grow = grow; });
section("own call property", function () { Shape.prototype.grow.call = function (self, k) { self.tag = 77; }; }, function () { delete Shape.prototype.grow.call; });
var base = Square.base;
section("base constructor replaced", function () { Square.base = function (tag) { this.tag = 3; this.extra = 1; }; Square.base.prototype = base.prototype; }, function () { Square.base = base; });
section("static value replaced", function () { Level.LOW = new Level(50); }, function () { Level.LOW = new Level(1); });
section("static function replaced", function () { Level.above = function () { return false; }; }, function () { Level.above = function (a, b) { return a.rank > b.rank; }; });
var call = Function.prototype.call;
section("Function.prototype.call replaced", function () { Function.prototype.call = function (self, x) { self.tag = 8; }; }, function () { Function.prototype.call = call; });
var many = [];
for (var r = 0; r < 40; r++) { many.push(r & 3 ? new A(r) : new B(r)); log.push("mixed " + new Sum().all(many)); }
console.log(log.join("\n"));
