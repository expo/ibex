# An engine in Laser

A second engine for whole programs, beside the one in `crates/`. It is written in [Laser](https://github.com/ccheever/laser), a small systems language. What is written in it checks every access to memory when it runs, and it doesn't compile if an object could be used after the collector took it; where the code says who holds an object (`held by`), the compiler believes it. The parts that are still C, and the C that your programs become, have no such checks. It shares nothing with the other engine yet, and nothing uses it unless it is asked for:

```
laser/build.sh target/release/laser PATH-TO-LASER    # once, about a minute and a half
target/release/ibex3c app.ts --aot=laser -o app --allow=print
```

`PATH-TO-LASER` is a checkout of ccheever/laser at the commit in the file `LASER`. The build needs Python 3, Lean (elan) for the checker of Laser, and a C compiler: Apple's clang on macOS, clang 20 with `lld` and LLVM's own tools on Linux. Clang 18 and 19 don't work on Linux with Arm.

**What works:** programs in JavaScript, TypeScript and JSX, of one file or of several that import each other by relative names, on macOS with Arm and on Linux with Arm or x86-64. They become C and then a program of their own. `target/release/laser/cc run app.ts` interprets one instead.

**What doesn't:** packages, `import()`, `node:` modules, `Intl`, phones and Windows, and everything that needs the engine inside of another program: values shared with Rust, `.ibc`, snapshots, the inspector. What it may do is fixed when a program is compiled: `--allow=…`, or `--allow-all`.

**A training run makes programs about twice as fast.** Without one, they are slower than those of `--aot=speed`:

```
laser/cc train.js --record app.types --allow-all      # runs the program and notes what it sees
TYPES=app.types laser/cc app.js -o app --allow-all
```

## Where things are

| | |
|---|---|
| `s/` | the runtime: heap, collector, interpreter, library. `ibex.lsr` lists its files |
| `compiler/` | from the source to bytecode and C. `driver.lsr` is where to begin |
| `src/vm/` | what is still C: calls of the system, and the headers that compiled programs use |
| `tests/` | small programs. `./test.sh CC` compares what they print with Node 24.24 (an older 24 prints a few things differently), `./test.sh CC aot` compiles them first |
