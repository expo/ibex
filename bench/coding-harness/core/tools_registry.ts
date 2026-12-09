// Realistic Claude-Code-scale tool registry, JSON Schema validator, permission engine,
// `.gitignore` rule compiler, and CLI/slash-command registry (~420 LOC of real code loaded at boot).

export interface JsonSchema {
  type: "object" | "string" | "number" | "integer" | "boolean" | "array";
  description?: string;
  required?: string[];
  properties?: Record<string, JsonSchema>;
  items?: JsonSchema;
  enum?: Array<string | number | boolean>;
  minLength?: number;
  maxLength?: number;
  minimum?: number;
  maximum?: number;
  pattern?: string;
  additionalProperties?: boolean;
}

export interface ToolSpec {
  name: string;
  category: "fs" | "search" | "exec" | "git" | "web" | "mcp" | "session" | "plan";
  readOnly: boolean;
  concurrencySafe: boolean;
  requiresApproval: boolean;
  description: string;
  inputSchema: JsonSchema;
  examples: Array<Record<string, unknown>>;
}

export interface ValidationIssue {
  path: string;
  message: string;
}

export function validateSchema(
  schema: JsonSchema,
  value: unknown,
  path = "$",
  out: ValidationIssue[] = [],
): ValidationIssue[] {
  if (schema.enum && !schema.enum.includes(value as string | number | boolean)) {
    out.push({ path, message: `value must be one of [${schema.enum.join(", ")}]` });
    return out;
  }
  switch (schema.type) {
    case "string": {
      if (typeof value !== "string") {
        out.push({ path, message: `expected string, got ${typeof value}` });
        return out;
      }
      if (schema.minLength !== undefined && value.length < schema.minLength) {
        out.push({ path, message: `length ${value.length} < minLength ${schema.minLength}` });
      }
      if (schema.maxLength !== undefined && value.length > schema.maxLength) {
        out.push({ path, message: `length ${value.length} > maxLength ${schema.maxLength}` });
      }
      if (schema.pattern !== undefined) {
        const re = new RegExp(schema.pattern);
        if (!re.test(value)) {
          out.push({ path, message: `does not match pattern ${schema.pattern}` });
        }
      }
      break;
    }
    case "number":
    case "integer": {
      if (typeof value !== "number" || !Number.isFinite(value)) {
        out.push({ path, message: `expected ${schema.type}, got ${typeof value}` });
        return out;
      }
      if (schema.type === "integer" && !Number.isInteger(value)) {
        out.push({ path, message: `expected integer, got ${value}` });
      }
      if (schema.minimum !== undefined && value < schema.minimum) {
        out.push({ path, message: `value ${value} < minimum ${schema.minimum}` });
      }
      if (schema.maximum !== undefined && value > schema.maximum) {
        out.push({ path, message: `value ${value} > maximum ${schema.maximum}` });
      }
      break;
    }
    case "boolean": {
      if (typeof value !== "boolean") {
        out.push({ path, message: `expected boolean, got ${typeof value}` });
      }
      break;
    }
    case "array": {
      if (!Array.isArray(value)) {
        out.push({ path, message: `expected array, got ${typeof value}` });
        return out;
      }
      if (schema.items) {
        for (let i = 0; i < value.length; i++) {
          validateSchema(schema.items, value[i], `${path}[${i}]`, out);
        }
      }
      break;
    }
    case "object": {
      if (value === null || typeof value !== "object" || Array.isArray(value)) {
        out.push({ path, message: "expected object" });
        return out;
      }
      const rec = value as Record<string, unknown>;
      if (schema.required) {
        for (let i = 0; i < schema.required.length; i++) {
          const req = schema.required[i];
          if (!(req in rec) || rec[req] === undefined) {
            out.push({ path: `${path}.${req}`, message: "missing required field" });
          }
        }
      }
      if (schema.properties) {
        const keys = Object.keys(rec);
        for (let i = 0; i < keys.length; i++) {
          const k = keys[i];
          const propSchema = schema.properties[k];
          if (propSchema) {
            validateSchema(propSchema, rec[k], `${path}.${k}`, out);
          } else if (schema.additionalProperties === false) {
            out.push({ path: `${path}.${k}`, message: "additional property not allowed" });
          }
        }
      }
      break;
    }
  }
  return out;
}

// Deterministic glob matcher (`*`, `**`, `?`, character classes) shared by `.gitignore` and permissions.
export function globMatch(pattern: string, input: string): boolean {
  let pi = 0;
  let si = 0;
  let starPi = -1;
  let starSi = -1;
  let starMatchesSlash = false;
  while (si < input.length) {
    if (pi < pattern.length && pattern[pi] === "*") {
      if (pi + 1 < pattern.length && pattern[pi + 1] === "*") {
        pi += 2;
        if (pi < pattern.length && pattern[pi] === "/") pi++;
        starPi = pi;
        starSi = si;
        starMatchesSlash = true;
      } else {
        starPi = ++pi;
        starSi = si;
        starMatchesSlash = false;
      }
    } else if (pi < pattern.length && (pattern[pi] === "?" || pattern[pi] === input[si])) {
      if (pattern[pi] === "?" && input[si] === "/") {
        if (starPi !== -1 && (starMatchesSlash || input[starSi] !== "/")) {
          pi = starPi;
          si = ++starSi;
          continue;
        }
        return false;
      }
      pi++;
      si++;
    } else if (starPi !== -1 && (starMatchesSlash || input[starSi] !== "/")) {
      pi = starPi;
      si = ++starSi;
    } else {
      return false;
    }
  }
  while (pi < pattern.length && pattern[pi] === "*") pi++;
  return pi === pattern.length;
}

export interface IgnoreRule {
  pattern: string;
  negated: boolean;
  dirOnly: boolean;
  anchored: boolean;
}

export class GitIgnoreMatcher {
  private rules: IgnoreRule[] = [];

  constructor(gitignoreText: string) {
    const lines = gitignoreText.split("\n");
    for (let i = 0; i < lines.length; i++) {
      let line = lines[i].trim();
      if (!line || line.startsWith("#")) continue;
      let negated = false;
      if (line.startsWith("!")) {
        negated = true;
        line = line.slice(1);
      }
      let dirOnly = false;
      if (line.endsWith("/")) {
        dirOnly = true;
        line = line.slice(0, -1);
      }
      const anchored = line.startsWith("/");
      if (anchored) line = line.slice(1);
      if (!line) continue;
      this.rules.push({ pattern: line, negated, dirOnly, anchored });
    }
  }

  isIgnored(relPath: string, isDir = false): boolean {
    let ignored = false;
    const base = relPath.includes("/") ? relPath.slice(relPath.lastIndexOf("/") + 1) : relPath;
    for (let i = 0; i < this.rules.length; i++) {
      const r = this.rules[i];
      if (r.dirOnly && !isDir) continue;
      let matched = false;
      if (r.anchored || r.pattern.includes("/")) {
        matched = globMatch(r.pattern, relPath) || globMatch(r.pattern + "/**", relPath);
      } else {
        matched = globMatch(r.pattern, base) || globMatch("**/" + r.pattern, relPath);
      }
      if (matched) ignored = !r.negated;
    }
    return ignored;
  }
}

export interface PermissionRule {
  effect: "allow" | "deny" | "ask";
  tool: string;
  pattern: string;
  reason: string;
}

export class PermissionEngine {
  private rules: PermissionRule[];
  constructor(extraRules: PermissionRule[] = []) {
    this.rules = [
      { effect: "deny", tool: "*", pattern: "**/.env*", reason: "secret env file" },
      { effect: "deny", tool: "*", pattern: "**/*.pem", reason: "private key file" },
      { effect: "deny", tool: "*", pattern: "**/id_rsa*", reason: "ssh key file" },
      { effect: "deny", tool: "*", pattern: "**/.git/config", reason: "git credentials" },
      { effect: "deny", tool: "Bash", pattern: "rm -rf /*", reason: "destructive command" },
      { effect: "allow", tool: "Bash", pattern: "/bin/echo*", reason: "safe echo command" },
      { effect: "allow", tool: "Bash", pattern: "git status*", reason: "read-only git" },
      { effect: "allow", tool: "Bash", pattern: "git diff*", reason: "read-only git" },
      { effect: "allow", tool: "Read", pattern: "pkg*/**", reason: "workspace source" },
      { effect: "allow", tool: "Edit", pattern: "pkg*/**", reason: "workspace source" },
      { effect: "allow", tool: "Write", pattern: "pkg*/**", reason: "workspace source" },
      { effect: "allow", tool: "Grep", pattern: "**", reason: "read-only search" },
      { effect: "allow", tool: "Glob", pattern: "**", reason: "read-only glob" },
      { effect: "allow", tool: "McpCall", pattern: "workspace/*", reason: "trusted local MCP" },
      ...extraRules,
    ];
  }

  evaluate(tool: string, target: string): { allowed: boolean; effect: string; reason: string } {
    for (let i = 0; i < this.rules.length; i++) {
      const r = this.rules[i];
      if ((r.tool === "*" || r.tool === tool) && globMatch(r.pattern, target)) {
        if (r.effect === "deny") return { allowed: false, effect: "deny", reason: r.reason };
      }
    }
    for (let i = 0; i < this.rules.length; i++) {
      const r = this.rules[i];
      if ((r.tool === "*" || r.tool === tool) && globMatch(r.pattern, target)) {
        if (r.effect === "allow") return { allowed: true, effect: "allow", reason: r.reason };
      }
    }
    return { allowed: false, effect: "ask", reason: "default deny" };
  }
}

export const BUILTIN_TOOL_SPECS: ToolSpec[] = [
  {
    name: "Read",
    category: "fs",
    readOnly: true,
    concurrencySafe: true,
    requiresApproval: false,
    description: "Read a file from the workspace with optional line offset and line limit.",
    inputSchema: {
      type: "object",
      required: ["file_path"],
      additionalProperties: false,
      properties: {
        file_path: { type: "string", minLength: 1, maxLength: 4096 },
        offset: { type: "integer", minimum: 1, maximum: 1000000 },
        limit: { type: "integer", minimum: 1, maximum: 20000 },
      },
    },
    examples: [{ file_path: "pkg00/mod00/file0000.ts", offset: 1, limit: 120 }],
  },
  {
    name: "Edit",
    category: "fs",
    readOnly: false,
    concurrencySafe: false,
    requiresApproval: true,
    description: "Apply an exact string replacement or multi-hunk unified diff patch to a file.",
    inputSchema: {
      type: "object",
      required: ["file_path", "old_string", "new_string"],
      additionalProperties: false,
      properties: {
        file_path: { type: "string", minLength: 1, maxLength: 4096 },
        old_string: { type: "string", minLength: 1 },
        new_string: { type: "string" },
        replace_all: { type: "boolean" },
      },
    },
    examples: [{ file_path: "pkg00/mod00/file0000.ts", old_string: "foo", new_string: "bar" }],
  },
  {
    name: "Write",
    category: "fs",
    readOnly: false,
    concurrencySafe: false,
    requiresApproval: true,
    description: "Create or overwrite a workspace file atomically.",
    inputSchema: {
      type: "object",
      required: ["file_path", "content"],
      additionalProperties: false,
      properties: {
        file_path: { type: "string", minLength: 1, maxLength: 4096 },
        content: { type: "string" },
      },
    },
    examples: [{ file_path: "pkg00/mod00/new.ts", content: "export const ok = true;\n" }],
  },
  {
    name: "MultiEdit",
    category: "fs",
    readOnly: false,
    concurrencySafe: false,
    requiresApproval: true,
    description: "Apply an ordered batch of non-overlapping edits atomically to a single file.",
    inputSchema: {
      type: "object",
      required: ["file_path", "edits"],
      additionalProperties: false,
      properties: {
        file_path: { type: "string", minLength: 1 },
        edits: {
          type: "array",
          items: {
            type: "object",
            required: ["old_string", "new_string"],
            properties: {
              old_string: { type: "string", minLength: 1 },
              new_string: { type: "string" },
            },
          },
        },
      },
    },
    examples: [],
  },
  {
    name: "Grep",
    category: "search",
    readOnly: true,
    concurrencySafe: true,
    requiresApproval: false,
    description: "Search file contents across the workspace using regex or literal matching with context.",
    inputSchema: {
      type: "object",
      required: ["pattern"],
      additionalProperties: false,
      properties: {
        pattern: { type: "string", minLength: 1, maxLength: 512 },
        path: { type: "string" },
        glob: { type: "string" },
        ignore_case: { type: "boolean" },
        context_lines: { type: "integer", minimum: 0, maximum: 20 },
        head_limit: { type: "integer", minimum: 1, maximum: 5000 },
      },
    },
    examples: [{ pattern: "export function compute_", glob: "**/*.ts", context_lines: 2 }],
  },
  {
    name: "Glob",
    category: "search",
    readOnly: true,
    concurrencySafe: true,
    requiresApproval: false,
    description: "Find files matching a glob pattern, honoring .gitignore rules.",
    inputSchema: {
      type: "object",
      required: ["pattern"],
      additionalProperties: false,
      properties: {
        pattern: { type: "string", minLength: 1 },
        path: { type: "string" },
      },
    },
    examples: [{ pattern: "pkg00/**/*.ts" }],
  },
  {
    name: "Bash",
    category: "exec",
    readOnly: false,
    concurrencySafe: false,
    requiresApproval: true,
    description: "Run a shell command in a workspace directory with bounded timeout and output capture.",
    inputSchema: {
      type: "object",
      required: ["command"],
      additionalProperties: false,
      properties: {
        command: { type: "string", minLength: 1, maxLength: 16384 },
        cwd: { type: "string" },
        timeout_ms: { type: "integer", minimum: 100, maximum: 600000 },
        run_in_background: { type: "boolean" },
      },
    },
    examples: [{ command: "/bin/echo ok", timeout_ms: 5000 }],
  },
  {
    name: "GitDiff",
    category: "git",
    readOnly: true,
    concurrencySafe: true,
    requiresApproval: false,
    description: "Inspect staged or unstaged git unified diffs across modified workspace paths.",
    inputSchema: {
      type: "object",
      additionalProperties: false,
      properties: {
        staged: { type: "boolean" },
        paths: { type: "array", items: { type: "string" } },
      },
    },
    examples: [{ staged: false }],
  },
  {
    name: "GitStatus",
    category: "git",
    readOnly: true,
    concurrencySafe: true,
    requiresApproval: false,
    description: "Report branch, tracking status, and modified/untracked files.",
    inputSchema: { type: "object", additionalProperties: false, properties: {} },
    examples: [{}],
  },
  {
    name: "WebFetch",
    category: "web",
    readOnly: true,
    concurrencySafe: true,
    requiresApproval: true,
    description: "Fetch an HTTPS document and convert its content to concise Markdown.",
    inputSchema: {
      type: "object",
      required: ["url", "prompt"],
      additionalProperties: false,
      properties: {
        url: { type: "string", minLength: 8, pattern: "^https?://" },
        prompt: { type: "string", minLength: 1 },
      },
    },
    examples: [],
  },
  {
    name: "McpListResources",
    category: "mcp",
    readOnly: true,
    concurrencySafe: true,
    requiresApproval: false,
    description: "List resources exposed by connected stdio MCP servers.",
    inputSchema: {
      type: "object",
      additionalProperties: false,
      properties: { server: { type: "string" } },
    },
    examples: [],
  },
  {
    name: "McpCall",
    category: "mcp",
    readOnly: false,
    concurrencySafe: true,
    requiresApproval: false,
    description: "Invoke a named tool on a connected stdio JSON-RPC MCP server.",
    inputSchema: {
      type: "object",
      required: ["server", "tool", "arguments"],
      additionalProperties: false,
      properties: {
        server: { type: "string", minLength: 1 },
        tool: { type: "string", minLength: 1 },
        arguments: { type: "object" },
      },
    },
    examples: [],
  },
  {
    name: "TodoWrite",
    category: "plan",
    readOnly: false,
    concurrencySafe: false,
    requiresApproval: false,
    description: "Update the structured multi-step task checklist for the active coding session.",
    inputSchema: {
      type: "object",
      required: ["todos"],
      additionalProperties: false,
      properties: {
        todos: {
          type: "array",
          items: {
            type: "object",
            required: ["id", "content", "status"],
            properties: {
              id: { type: "string", minLength: 1 },
              content: { type: "string", minLength: 1 },
              status: { type: "string", enum: ["pending", "in_progress", "completed"] },
            },
          },
        },
      },
    },
    examples: [],
  },
  {
    name: "CompactSession",
    category: "session",
    readOnly: false,
    concurrencySafe: false,
    requiresApproval: false,
    description: "Summarize and compact older transcript turns into a deterministic checkpoint.",
    inputSchema: {
      type: "object",
      additionalProperties: false,
      properties: { keep_last: { type: "integer", minimum: 1, maximum: 500 } },
    },
    examples: [{ keep_last: 20 }],
  },
  {
    name: "SubagentSpawn",
    category: "plan",
    readOnly: false,
    concurrencySafe: true,
    requiresApproval: false,
    description: "Delegate a scoped research or verification subtask to an isolated worker.",
    inputSchema: {
      type: "object",
      required: ["role", "prompt"],
      additionalProperties: false,
      properties: {
        role: { type: "string", minLength: 1, maxLength: 64 },
        prompt: { type: "string", minLength: 1 },
        read_only: { type: "boolean" },
      },
    },
    examples: [],
  },
  {
    name: "NotebookEdit",
    category: "fs",
    readOnly: false,
    concurrencySafe: false,
    requiresApproval: true,
    description: "Replace, insert, or delete a cell in a Jupyter notebook file.",
    inputSchema: {
      type: "object",
      required: ["notebook_path", "cell_index", "new_source"],
      additionalProperties: false,
      properties: {
        notebook_path: { type: "string", minLength: 1 },
        cell_index: { type: "integer", minimum: 0 },
        new_source: { type: "string" },
        cell_type: { type: "string", enum: ["code", "markdown"] },
      },
    },
    examples: [],
  },
];

export const TOOL_BY_NAME: Map<string, ToolSpec> = new Map(
  BUILTIN_TOOL_SPECS.map((t) => [t.name, t]),
);

export const SLASH_COMMANDS: ReadonlyArray<{ name: string; usage: string; summary: string }> = [
  { name: "/help", usage: "/help [topic]", summary: "Show interactive keybindings and commands" },
  { name: "/compact", usage: "/compact [instructions]", summary: "Compact conversation context" },
  { name: "/clear", usage: "/clear", summary: "Reset active conversation history" },
  { name: "/cost", usage: "/cost", summary: "Show session token usage and estimated cost" },
  { name: "/diff", usage: "/diff [path]", summary: "Render colorized unified diff of changes" },
  { name: "/model", usage: "/model <id>", summary: "Switch active reasoning model" },
  { name: "/mcp", usage: "/mcp [status|restart]", summary: "Inspect connected MCP stdio servers" },
  { name: "/permissions", usage: "/permissions [list|allow|deny]", summary: "Manage tool policies" },
  { name: "/plan", usage: "/plan", summary: "Toggle read-only planning mode" },
  { name: "/resume", usage: "/resume <session-id>", summary: "Restore saved SQLite transcript" },
  { name: "/review", usage: "/review [base-ref]", summary: "Audit uncommitted changes" },
  { name: "/status", usage: "/status", summary: "Print workspace, git, and runtime health" },
];

export function buildSystemPromptFingerprint(): { toolCount: number; schemaBytes: number; cmdCount: number } {
  let schemaBytes = 0;
  for (let i = 0; i < BUILTIN_TOOL_SPECS.length; i++) {
    schemaBytes += JSON.stringify(BUILTIN_TOOL_SPECS[i].inputSchema).length;
  }
  return {
    toolCount: BUILTIN_TOOL_SPECS.length,
    schemaBytes,
    cmdCount: SLASH_COMMANDS.length,
  };
}
