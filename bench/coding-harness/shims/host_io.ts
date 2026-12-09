// @ref LLP 0025#31-symmetrical-hostio-shim-shimsio-ibexts-shimsio-bunts-120-loc-each
export interface KernelPack {
  scanSseFrames(
    buf: Uint8Array,
    len: number,
    outSpans: Int32Array,
    outCap: number,
    outMeta: Int32Array,
  ): number;
  hashLines(
    buf: Uint8Array,
    len: number,
    outHashes: Int32Array,
    outStarts: Int32Array,
    outLens: Int32Array,
    maxLines: number,
  ): number;
  myersDiffLines(
    aHashes: Int32Array,
    n: number,
    bHashes: Int32Array,
    m: number,
    scratchV: Int32Array,
    trace: Int32Array,
    maxD: number,
    outOps: Int32Array,
    outCap: number,
  ): number;
  scoreFuzzyBatch(
    pathsBuf: Uint8Array,
    pathStarts: Int32Array,
    pathLens: Int32Array,
    numPaths: number,
    query: Uint8Array,
    queryLen: number,
    outScores: Int32Array,
  ): number;
  grepLiteralLines(
    buf: Uint8Array,
    len: number,
    pat: Uint8Array,
    patLen: number,
    ignoreCase: number,
    outLines: Int32Array,
    maxOut: number,
  ): number;
  diffTerminalGrid(
    prevCells: Int32Array,
    nextCells: Int32Array,
    rows: number,
    cols: number,
    outRuns: Int32Array,
    maxRuns: number,
  ): number;
}

export interface StdioPipeProc {
  writeLine(line: string): void;
  readLine(): Promise<string | null>;
  close(): Promise<number>;
}

export interface DbStmt {
  run(...args: unknown[]): unknown;
  get(...args: unknown[]): Record<string, unknown> | undefined;
  all(...args: unknown[]): Array<Record<string, unknown>>;
}

export interface DbConn {
  exec(sql: string): void;
  prepare(sql: string): DbStmt;
  close(): void;
}

export interface SpawnResult {
  stdout: string;
  stderr: string;
  exitCode: number;
}

export interface HostIO {
  argv(): string[];
  fetchStream(url: string, signal?: AbortSignal): Promise<AsyncIterable<Uint8Array>>;
  spawn(cmd: string, args: string[], cwd?: string): Promise<SpawnResult>;
  spawnStdio(cmd: string, args: string[], cwd?: string): StdioPipeProc;
  readFileBytes(path: string): Uint8Array;
  readFileUtf8(path: string): string;
  writeFileUtf8(path: string, content: string): void;
  statSize(path: string): number;
  readdirRecursive(rootDir: string): string[];
  openDb(path: string): DbConn;
  sha256Hex(data: string | Uint8Array): string;
  hrtimeMs(): number;
  writeOut(text: string): void;
  sleepMs(ms: number): Promise<void>;
}
