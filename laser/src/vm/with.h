/* What compiled code calls in the interpreter. */
/* The methods that go over an array and call a function for each element. */
enum { O_EACH, O_MAP, O_FILTER, O_REDUCE, O_SOME, O_EVERY, O_FIND, O_FINDINDEX, O_FLATMAP };
/* Goes on in the interpreter from the place X.site, with the values in P.save. Gives what the function returns, with
   X.unwind = 3 if compiled code cannot use it. */
SPARES u64 resume(void);
u64 resume_in(u32 gs);
u32 gen_new(u32 fn); u64 async_call(u32 s);
u64 it_op(u32 what, u64 t, u64 x, u32 site);
void it_bad(u64 x);
/* A Map, a Set or one of its iterators as an iterator at a place. Anything else stays what it is. */
u64 opened(u64 v, int what, u32 data, i64 pos);
/* What is left of something from a place on, as a list, and a list of n times `undefined`. */
u64 left_of(u64 v, i64 from);
u64 left_in(u32 map, int what, u32 data, i64 pos);
u64 blanks(i64 n);
/* The rest of a method that goes over an array: y is what the function gave for the element x at place i, which
   compiled code cannot use. */
u64 over_on(int what, u64 l, u64 f, u64 t, u64 r, i64 i, i64 n, u64 x, u64 y);
/* The same for Array.from and the like: y is for place i of r, and the rest of what to go over is in a list. */
u64 from_on(u64 r, u64 f, u64 t, i64 i, u64 rest, u64 y);
u64 each_in(u64 m, u64 f, u64 t, u64 it);
/* What a comparison gave that compiled code cannot use, as a number, and one that calls any function. */
f64 compared(void);
void sorted_back(u32 r, u32 h, const void *p, i64 n, i64 all);
f64 compare(u64 f, u64 a, u64 b);
__attribute__((cold)) void too_deep(int line), no_prop(int line, u64 v, u64 key, int set), no_call(int line, u64 v);
bool grouped(void);
f64 math_rand(void);
/* Whether a text can say how the other arguments of console.log() are to be shown. */
FN bool has_format(u32 s) { for (u32 i = 0; i < LEN(s); i++) if (unit(s, i) == '%') return true; return false; }
