import * as fs from "node:fs";
import * as path from "node:path";
import { spawn as nodeSpawn } from "node:child_process";
import { createHash } from "node:crypto";
import { DatabaseSync } from "node:sqlite";
import type { DbConn, HostIO, SpawnResult, StdioPipeProc } from "./host_io.ts";

// @ref LLP 0025#31-symmetrical-hostio-shim-shimsio-ibexts-shimsio-bunts-120-loc-each
function walkSorted(rootDir: string): string[] {
  const out: string[] = [];
  const stack: Array<{ abs: string; rel: string }> = [{ abs: rootDir, rel: "" }];
  while (stack.length > 0) {
    const cur = stack.pop()!;
    const entries = fs.readdirSync(cur.abs, { withFileTypes: true }) as Array<{
      name: string;
      isDirectory(): boolean;
      isFile(): boolean;
    }>;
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

export function createIbexHostIO(): HostIO {
  const td = new TextDecoder();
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

    spawn(cmd: string, args: string[], cwd?: string): Promise<SpawnResult> {
      return new Promise((resolve, reject) => {
        const ch = nodeSpawn(cmd, args, cwd ? { cwd } : {});
        let stdout = "";
        let stderr = "";
        ch.stdout.on("data", (d: Uint8Array | string) => {
          stdout += typeof d === "string" ? d : td.decode(d, { stream: true });
        });
        ch.stderr.on("data", (d: Uint8Array | string) => {
          stderr += typeof d === "string" ? d : td.decode(d, { stream: true });
        });
        ch.on("error", (err: Error) => reject(err));
        ch.on("close", (code: number) => {
          resolve({ stdout, stderr, exitCode: code ?? 0 });
        });
      });
    },

    spawnStdio(cmd: string, args: string[], cwd?: string): StdioPipeProc {
      const ch = nodeSpawn(cmd, args, cwd ? { cwd } : {});
      const lineDec = new TextDecoder();
      let buf = "";
      const queue: string[] = [];
      const waiters: Array<(line: string | null) => void> = [];
      let closed = false;
      let exitCode = 0;
      const exitPromise = new Promise<number>((resolve) => {
        ch.on("close", (code: number) => {
          closed = true;
          exitCode = code ?? 0;
          if (buf.length > 0) {
            queue.push(buf);
            buf = "";
          }
          while (waiters.length > 0) {
            const w = waiters.shift()!;
            w(queue.length > 0 ? queue.shift()! : null);
          }
          resolve(exitCode);
        });
      });
      ch.stdout.on("data", (d: Uint8Array | string) => {
        buf += typeof d === "string" ? d : lineDec.decode(d, { stream: true });
        let nl = buf.indexOf("\n");
        while (nl !== -1) {
          const line = buf.slice(0, nl);
          buf = buf.slice(nl + 1);
          if (waiters.length > 0) waiters.shift()!(line);
          else queue.push(line);
          nl = buf.indexOf("\n");
        }
      });
      return {
        writeLine(line: string): void {
          ch.stdin.write(line + "\n");
        },
        readLine(): Promise<string | null> {
          if (queue.length > 0) return Promise.resolve(queue.shift()!);
          if (closed) return Promise.resolve(null);
          return new Promise((resolve) => waiters.push(resolve));
        },
        close(): Promise<number> {
          try {
            ch.stdin.end();
          } catch {
            // ignore
          }
          return exitPromise;
        },
      };
    },

    readFileBytes(p: string): Uint8Array {
      const b = fs.readFileSync(p) as Uint8Array;
      return new Uint8Array(b.buffer, b.byteOffset, b.byteLength);
    },

    readFileUtf8(p: string): string {
      return fs.readFileSync(p, "utf8") as string;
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
      const db = new DatabaseSync(p);
      return {
        exec(sql: string) {
          db.exec(sql);
        },
        prepare(sql: string) {
          const stmt = db.prepare(sql);
          return {
            run: (...args: unknown[]) => stmt.run(...args),
            get: (...args: unknown[]) => stmt.get(...args) as Record<string, unknown> | undefined,
            all: (...args: unknown[]) => stmt.all(...args) as Array<Record<string, unknown>>,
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
