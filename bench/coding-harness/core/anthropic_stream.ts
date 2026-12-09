// Realistic Claude-Code-scale Anthropic SSE JSON delta parser, incremental tool-call JSON
// assembler, schema validation, and session transcript / token-budget manager.

import { TOOL_BY_NAME, validateSchema } from "./tools_registry.ts";

export interface CompletedToolCall {
  id: string;
  name: string;
  input: Record<string, unknown>;
  valid: boolean;
  issueCount: number;
}

export class AnthropicStreamAssembler {
  public textChars = 0;
  public thinkingChars = 0;
  public parsedEvents = 0;
  public jsonErrors = 0;
  public validToolCalls = 0;
  public invalidToolCalls = 0;
  public completedTools: CompletedToolCall[] = [];
  public tokenDigest = 2166136261 | 0;

  private activeToolId = "";
  private activeToolName = "";
  private activeToolJson = "";

  feedDataPayload(payload: string): string | null {
    if (!payload || payload === "[DONE]") return null;
    let ev: Record<string, unknown>;
    try {
      ev = JSON.parse(payload) as Record<string, unknown>;
    } catch {
      this.jsonErrors++;
      return null;
    }
    this.parsedEvents++;
    const type = ev.type;
    if (type === "content_block_start") {
      const cb = ev.content_block as Record<string, unknown> | undefined;
      if (cb && cb.type === "tool_use") {
        this.activeToolId = String(cb.id ?? "");
        this.activeToolName = String(cb.name ?? "");
        this.activeToolJson = "";
      }
      return null;
    }
    if (type === "content_block_delta") {
      const delta = ev.delta as Record<string, unknown> | undefined;
      if (!delta) return null;
      if (delta.type === "text_delta" && typeof delta.text === "string") {
        const txt = delta.text;
        this.textChars += txt.length;
        this.mixHash(txt);
        return txt;
      }
      if (delta.type === "thinking_delta" && typeof delta.thinking === "string") {
        this.thinkingChars += delta.thinking.length;
        this.mixHash(delta.thinking);
        return null;
      }
      if (delta.type === "input_json_delta" && typeof delta.partial_json === "string") {
        this.activeToolJson += delta.partial_json;
        this.mixHash(delta.partial_json);
        return null;
      }
    }
    if (type === "content_block_stop" && this.activeToolName) {
      let parsed: Record<string, unknown> = {};
      let ok = true;
      let issues = 0;
      try {
        const v = JSON.parse(this.activeToolJson || "{}");
        if (v && typeof v === "object" && !Array.isArray(v)) {
          parsed = v as Record<string, unknown>;
        } else {
          ok = false;
          issues = 1;
        }
      } catch {
        ok = false;
        issues = 1;
      }
      const spec = TOOL_BY_NAME.get(this.activeToolName);
      if (ok && spec) {
        const errs = validateSchema(spec.inputSchema, parsed);
        issues = errs.length;
        ok = errs.length === 0;
      }
      if (ok) this.validToolCalls++;
      else this.invalidToolCalls++;
      if (this.completedTools.length < 256) {
        this.completedTools.push({
          id: this.activeToolId,
          name: this.activeToolName,
          input: parsed,
          valid: ok,
          issueCount: issues,
        });
      }
      this.activeToolId = "";
      this.activeToolName = "";
      this.activeToolJson = "";
    }
    return null;
  }

  private mixHash(s: string): void {
    let h = this.tokenDigest;
    const step = s.length > 64 ? 4 : 1;
    for (let i = 0; i < s.length; i += step) {
      h = Math.imul(h ^ s.charCodeAt(i), 16777619) | 0;
    }
    this.tokenDigest = h;
  }
}

export interface SessionMessage {
  turn: number;
  role: "user" | "assistant";
  tool: string;
  file: string;
  tokens: number;
  blocks: Array<{ type: string; text: string }>;
}

export class ContextWindowManager {
  private messages: SessionMessage[] = [];
  private totalTokens = 0;
  public compactions = 0;
  private readonly maxTokens: number;

  constructor(maxTokens = 64000) {
    this.maxTokens = maxTokens;
  }

  push(msg: SessionMessage): boolean {
    this.messages.push(msg);
    this.totalTokens += msg.tokens;
    if (this.totalTokens > this.maxTokens && this.messages.length > 40) {
      const keep = 24;
      const dropped = this.messages.length - keep;
      let droppedToks = 0;
      for (let i = 0; i < dropped; i++) droppedToks += this.messages[i].tokens;
      this.messages = this.messages.slice(dropped);
      this.totalTokens = Math.max(0, this.totalTokens - droppedToks);
      this.compactions++;
      return true;
    }
    return false;
  }

  size(): number {
    return this.messages.length;
  }

  tokens(): number {
    return this.totalTokens;
  }

  snapshotDigestSource(): string {
    const tail = this.messages.slice(-8);
    return tail.map((m) => `${m.turn}:${m.role}:${m.tool}:${m.tokens}:${m.blocks.length}`).join("|");
  }
}
