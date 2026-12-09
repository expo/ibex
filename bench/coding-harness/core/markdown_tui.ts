// Streaming Markdown parser, TypeScript/Rust/Diff syntax highlighter, and virtual
// 120x40 ANSI terminal framebuffer + minimal escape-sequence patch generator.

import type { KernelPack } from "../shims/host_io.ts";

export const STYLE_DEFAULT = 0;
export const STYLE_HEADING = 1;
export const STYLE_BOLD = 2;
export const STYLE_CODE = 3;
export const STYLE_KEYWORD = 4;
export const STYLE_STRING = 5;
export const STYLE_NUMBER = 6;
export const STYLE_COMMENT = 7;
export const STYLE_DIFF_ADD = 8;
export const STYLE_DIFF_DEL = 9;
export const STYLE_DIFF_HUNK = 10;
export const STYLE_DIM = 11;

const STYLE_ANSI: readonly string[] = [
  "\x1b[0m",
  "\x1b[1;36m",
  "\x1b[1m",
  "\x1b[33m",
  "\x1b[35m",
  "\x1b[32m",
  "\x1b[34m",
  "\x1b[90m",
  "\x1b[32m",
  "\x1b[31m",
  "\x1b[36m",
  "\x1b[2m",
];

const TS_KEYWORDS = new Set([
  "import", "export", "from", "const", "let", "var", "function", "return", "if", "else",
  "for", "while", "switch", "case", "break", "continue", "async", "await", "try", "catch",
  "finally", "throw", "new", "class", "interface", "type", "extends", "implements", "typeof",
  "true", "false", "null", "undefined", "void", "number", "string", "boolean", "fn", "pub",
  "struct", "enum", "match", "impl", "use", "mut",
]);

export interface StyledSpan {
  text: string;
  style: number;
}

export interface RenderedLine {
  spans: StyledSpan[];
}

export function highlightCodeLine(line: string, lang: string): StyledSpan[] {
  if (lang === "diff") {
    if (line.startsWith("@@")) return [{ text: line, style: STYLE_DIFF_HUNK }];
    if (line.startsWith("+") && !line.startsWith("+++")) return [{ text: line, style: STYLE_DIFF_ADD }];
    if (line.startsWith("-") && !line.startsWith("---")) return [{ text: line, style: STYLE_DIFF_DEL }];
    return [{ text: line, style: STYLE_DIM }];
  }
  const spans: StyledSpan[] = [];
  let i = 0;
  const n = line.length;
  while (i < n) {
    const ch = line.charCodeAt(i);
    if (ch === 47 && i + 1 < n && line.charCodeAt(i + 1) === 47) {
      spans.push({ text: line.slice(i), style: STYLE_COMMENT });
      break;
    }
    if (ch === 34 || ch === 39 || ch === 96) {
      const start = i++;
      while (i < n) {
        const c = line.charCodeAt(i++);
        if (c === 92 && i < n) {
          i++;
        } else if (c === ch) {
          break;
        }
      }
      spans.push({ text: line.slice(start, i), style: STYLE_STRING });
      continue;
    }
    if (ch >= 48 && ch <= 57) {
      const start = i++;
      while (i < n) {
        const c = line.charCodeAt(i);
        if ((c >= 48 && c <= 57) || (c >= 65 && c <= 70) || (c >= 97 && c <= 102) || c === 120 || c === 46 || c === 95) {
          i++;
        } else {
          break;
        }
      }
      spans.push({ text: line.slice(start, i), style: STYLE_NUMBER });
      continue;
    }
    if ((ch >= 65 && ch <= 90) || (ch >= 97 && ch <= 122) || ch === 95 || ch === 36) {
      const start = i++;
      while (i < n) {
        const c = line.charCodeAt(i);
        if ((c >= 65 && c <= 90) || (c >= 97 && c <= 122) || (c >= 48 && c <= 57) || c === 95 || c === 36) {
          i++;
        } else {
          break;
        }
      }
      const word = line.slice(start, i);
      spans.push({ text: word, style: TS_KEYWORDS.has(word) ? STYLE_KEYWORD : STYLE_DEFAULT });
      continue;
    }
    const start = i++;
    while (i < n) {
      const c = line.charCodeAt(i);
      if (
        c === 47 || c === 34 || c === 39 || c === 96 ||
        (c >= 48 && c <= 57) || (c >= 65 && c <= 90) || (c >= 97 && c <= 122) || c === 95 || c === 36
      ) {
        break;
      }
      i++;
    }
    spans.push({ text: line.slice(start, i), style: STYLE_DEFAULT });
  }
  return spans;
}

function parseInlineMarkdown(line: string): StyledSpan[] {
  const spans: StyledSpan[] = [];
  let i = 0;
  const n = line.length;
  let plainStart = 0;
  const flushPlain = (end: number) => {
    if (end > plainStart) spans.push({ text: line.slice(plainStart, end), style: STYLE_DEFAULT });
  };
  while (i < n) {
    if (line.charCodeAt(i) === 96) {
      const close = line.indexOf("`", i + 1);
      if (close > i) {
        flushPlain(i);
        spans.push({ text: line.slice(i + 1, close), style: STYLE_CODE });
        i = close + 1;
        plainStart = i;
        continue;
      }
    } else if (line.charCodeAt(i) === 42 && i + 1 < n && line.charCodeAt(i + 1) === 42) {
      const close = line.indexOf("**", i + 2);
      if (close > i + 1) {
        flushPlain(i);
        spans.push({ text: line.slice(i + 2, close), style: STYLE_BOLD });
        i = close + 2;
        plainStart = i;
        continue;
      }
    }
    i++;
  }
  flushPlain(n);
  return spans;
}

export class StreamingMarkdownRenderer {
  private partial = "";
  private inFence = false;
  private fenceLang = "";
  public lines: RenderedLine[] = [];

  appendDelta(text: string): void {
    this.partial += text;
    let nl = this.partial.indexOf("\n");
    while (nl !== -1) {
      const raw = this.partial.slice(0, nl);
      this.partial = this.partial.slice(nl + 1);
      this.consumeLine(raw.endsWith("\r") ? raw.slice(0, -1) : raw);
      nl = this.partial.indexOf("\n");
    }
  }

  flush(): void {
    if (this.partial.length > 0) {
      this.consumeLine(this.partial);
      this.partial = "";
    }
  }

  private consumeLine(line: string): void {
    if (line.startsWith("```")) {
      if (!this.inFence) {
        this.inFence = true;
        this.fenceLang = line.slice(3).trim().toLowerCase();
        this.lines.push({ spans: [{ text: `── ${this.fenceLang || "code"} ──`, style: STYLE_DIM }] });
      } else {
        this.inFence = false;
        this.fenceLang = "";
        this.lines.push({ spans: [{ text: "────────", style: STYLE_DIM }] });
      }
      return;
    }
    if (this.inFence) {
      this.lines.push({ spans: highlightCodeLine(line, this.fenceLang) });
      return;
    }
    if (line.startsWith("#")) {
      this.lines.push({ spans: [{ text: line, style: STYLE_HEADING }] });
      return;
    }
    this.lines.push({ spans: parseInlineMarkdown(line) });
  }
}

export class TerminalCompositor {
  readonly rows: number;
  readonly cols: number;
  private prev: Int32Array;
  private next: Int32Array;
  private runsBuf: Int32Array;
  public totalFrames = 0;
  public totalDirtyRuns = 0;
  public totalAnsiBytes = 0;
  public frameHash = 2166136261 | 0;

  constructor(rows = 40, cols = 120) {
    this.rows = rows;
    this.cols = cols;
    this.prev = new Int32Array(rows * cols);
    this.next = new Int32Array(rows * cols);
    this.runsBuf = new Int32Array(rows * 16 * 3);
    this.prev.fill(32);
  }

  renderFrame(kernels: KernelPack, docLines: RenderedLine[], statusBar: string): void {
    const rows = this.rows;
    const cols = this.cols;
    const next = this.next;
    next.fill(32);

    const bodyRows = rows - 1;
    const startLine = Math.max(0, docLines.length - bodyRows);
    for (let r = 0; r < bodyRows; r++) {
      const dl = docLines[startLine + r];
      if (!dl) continue;
      let col = 0;
      const rowOff = r * cols;
      for (let s = 0; s < dl.spans.length && col < cols; s++) {
        const sp = dl.spans[s];
        const stBits = (sp.style & 0x1f) << 21;
        const txt = sp.text;
        for (let k = 0; k < txt.length && col < cols; k++) {
          next[rowOff + col] = stBits | (txt.charCodeAt(k) & 0x1fffff);
          col++;
        }
      }
    }

    // Bottom status bar
    const statusOff = (rows - 1) * cols;
    const statusStyle = (STYLE_DIM & 0x1f) << 21;
    for (let c = 0; c < statusBar.length && c < cols; c++) {
      next[statusOff + c] = statusStyle | (statusBar.charCodeAt(c) & 0x1fffff);
    }

    const maxRuns = (this.runsBuf.length / 3) | 0;
    const runCount = kernels.diffTerminalGrid(this.prev, next, rows, cols, this.runsBuf, maxRuns);
    const clamped = Math.min(runCount, maxRuns);
    let patch = "";
    let curStyle = -1;
    for (let i = 0; i < clamped; i++) {
      const r = this.runsBuf[i * 3];
      const c0 = this.runsBuf[i * 3 + 1];
      const len = this.runsBuf[i * 3 + 2];
      patch += `\x1b[${r + 1};${c0 + 1}H`;
      const base = r * cols + c0;
      for (let j = 0; j < len; j++) {
        const cell = next[base + j];
        const st = (cell >>> 21) & 0x1f;
        const cp = cell & 0x1fffff;
        if (st !== curStyle) {
          patch += STYLE_ANSI[st] ?? "\x1b[0m";
          curStyle = st;
        }
        patch += String.fromCharCode(cp >= 32 && cp < 127 ? cp : 32);
      }
    }
    if (curStyle > 0) patch += "\x1b[0m";

    // Deterministic FNV-1a over emitted ANSI patch
    let h = this.frameHash;
    for (let i = 0; i < patch.length; i++) {
      h = Math.imul(h ^ patch.charCodeAt(i), 16777619) | 0;
    }
    this.frameHash = h;
    this.totalFrames++;
    this.totalDirtyRuns += runCount;
    this.totalAnsiBytes += patch.length;

    // Swap buffers (zero allocation)
    const tmp = this.prev;
    this.prev = this.next;
    this.next = tmp;
  }
}
