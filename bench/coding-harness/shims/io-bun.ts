import * as fs from "node:fs";
import * as path from "node:path";
import { createHash } from "node:crypto";
import { Database } from "bun:sqlite";
import type { DbConn, HostIO, SpawnResult, StdioPipeProc } from "./host_io.ts";

// @ref LLP 0025#31-symmetrical-hostio-shim-shimsio-ibexts-shimsio-bunts-120-loc-each
function walkSorted(rootDir: string): string[] {
  const out: string[] = [];
  const stack: Array<{ abs: string; rel: string }> = [{ abs: rootDir, rel: "" }];
  while (stack.length > 0) {
    const cur = stack.pop()!;
    const entries = fs.readdirSync(cur.abs, { withFileTypes: true });
    for (let i = 0; i < entries.length; i++) {
      const ent = entries[i];
      const rel = cur.rel ? cur.rel + "/" + ent.name : ent.name;
      const abs = path.join(cur.abs, ent.name);
      if (ent.isDirectory()) {
        stack.push({ abs, rel });
      } else if (ent.isFile()) {
        out.push(rel);
      }
    }
  }
  out.sort();
  return out;
}

export function createBunHostIO(): HostIO {
  return {
    argv(): string[] {
      return process.argv.slice(1);
    },

    async fetchStream(url: string, signal?: AbortSignal): Promise<AsyncIterable<Uint8Array>> {
      const res = await fetch(url, signal ? { signal } : undefined);
      if (!res.ok) {
        throw new Error(`HTTP ${res.status} for ${url}`);
      }
      const body = res.body;
      if (!body) {
        return {
          async *[Symbol.asyncIterator]() {
            return;
          },
        };
      }
      const reader = body.getReader();
      return {
        [Symbol.asyncIterator](): AsyncIterator<Uint8Array> {
          return {
            async next(): Promise<IteratorResult<Uint8Array>> {
              while (true) {
                const step = await reader.read();
                if (step.done) {
                  try {
                    reader.releaseLock();
                  } catch {
                    // ignore
                  }
                  return { done: true, value: undefined };
                }
                if (step.value && step.value.byteLength > 0) {
                  return { done: false, value: step.value };
                }
              }
            },
            return(): Promise<IteratorResult<Uint8Array>> {
              try {
                reader.releaseLock();
              } catch {
                // ignore
              }
              return Promise.resolve({ done: true, value: undefined });
            },
          };
        },
      };
    },

    async spawn(cmd: string, args: string[], cwd?: string): Promise<SpawnResult> {
      const proc = Bun.spawn([cmd, ...args], {
        cwd,
        stdout: "pipe",
        stderr: "pipe",
      });
      const [stdout, stderr, exitCode] = await Promise.all([
        new Response(proc.stdout).text(),
        new Response(proc.stderr).text(),
        proc.exited,
      ]);
      return { stdout, stderr, exitCode };
    },

    spawnStdio(cmd: string, args: string[], cwd?: string): StdioPipeProc {
      const proc = Bun.spawn([cmd, ...args], {
        cwd,
        stdin: "pipe",
        stdout: "pipe",
        stderr: "pipe",
      });
      const reader = (proc.stdout as ReadableStream<Uint8Array>).getReader();
      const lineDec = new TextDecoder();
      let buf = "";
      let eof = false;
      return {
        writeLine(line: string): void {
          proc.stdin.write(line + "\n");
          proc.stdin.flush();
        },
        async readLine(): Promise<string | null> {
          while (true) {
            const nl = buf.indexOf("\n");
            if (nl !== -1) {
              const line = buf.slice(0, nl);
              buf = buf.slice(nl + 1);
              return line;
            }
            if (eof) {
              if (buf.length > 0) {
                const last = buf;
                buf = "";
                return last;
              }
              return null;
            }
            const step = await reader.read();
            if (step.done) {
              eof = true;
            } else if (step.value) {
              buf += lineDec.decode(step.value, { stream: true });
            }
          }
        },
        async close(): Promise<number> {
          try {
            proc.stdin.end();
          } catch {
            // ignore
          }
          try {
            reader.releaseLock();
          } catch {
            // ignore
          }
          return await proc.exited;
        },
      };
    },

    readFileBytes(p: string): Uint8Array {
      const b = fs.readFileSync(p);
      return new Uint8Array(b.buffer, b.byteOffset, b.byteLength);
    },

    readFileUtf8(p: string): string {
      return fs.readFileSync(p, "utf8");
    },

    writeFileUtf8(p: string, content: string): void {
      fs.writeFileSync(p, content, "utf8");
    },

    statSize(p: string): number {
      return fs.statSync(p).size;
    },

    readdirRecursive(rootDir: string): string[] {
      return walkSorted(rootDir);
    },

    openDb(p: string): DbConn {
      const db = new Database(p);
      return {
        exec(sql: string) {
          db.exec(sql);
        },
        prepare(sql: string) {
          const stmt = db.prepare(sql);
          return {
            run: (...args: unknown[]) => stmt.run(...(args as any[])),
            get: (...args: unknown[]) => (stmt.get(...(args as any[])) ?? undefined) as Record<string, unknown> | undefined,
            all: (...args: unknown[]) => stmt.all(...(args as any[])) as Array<Record<string, unknown>>,
          };
        },
        close() {
          db.close();
        },
      };
    },

    sha256Hex(data: string | Uint8Array): string {
      return createHash("sha256").update(data).digest("hex");
    },

    hrtimeMs(): number {
      return Number(process.hrtime.bigint()) / 1e6;
    },

    writeOut(text: string): void {
      process.stdout.write(text);
    },

    sleepMs(ms: number): Promise<void> {
      return new Promise((resolve) => setTimeout(resolve, ms));
    },
  };
}
