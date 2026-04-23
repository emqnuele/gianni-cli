import fs from "fs";
import path from "path";
import os from "os";

const CONFIG_DIR = path.join(os.homedir(), ".gianni");
const CONFIG_FILE = path.join(CONFIG_DIR, "config.json");
const SESSIONS_DIR = path.join(CONFIG_DIR, "sessions");

export interface GianniConfig {
  apiKey?: string;
  model: string;
  permissions: {
    mode: "ask" | "auto" | "deny";
    allowlist: string[];
    denylist: string[];
  };
}

const DEFAULTS: GianniConfig = {
  model: "moonshotai/kimi-k2.6",
  permissions: {
    mode: "ask",
    allowlist: [
      "ls", "pwd", "cat", "echo", "which", "whoami", "date",
      "git status", "git log", "git diff", "node --version",
      "npm list", "python --version", "python3 --version",
    ],
    denylist: [],
  },
};

export const SUGGESTED_MODELS = [
  { id: "moonshotai/kimi-k2.6", label: "Kimi K2.6 (default)" },
  { id: "minimax/minimax-m2.5:free", label: "MiniMax M2.5 (free)" },
  { id: "minimax/minimax-m2.7", label: "MiniMax M2.7" },
  { id: "qwen/qwen3.6-plus", label: "Qwen 3.6 Plus" },
  { id: "anthropic/claude-sonnet-3-6", label: "Claude 3.6 Sonnet" },
  { id: "anthropic/claude-haiku-4-5", label: "Claude Haiku 4.5" },
  { id: "openai/gpt-oss-120b:free", label: "GPT OSS 120B (free)" },
  { id: "google/gemini-3.1-flash-lite-preview", label: "Gemini 3.1 Flash Lite Preview" },
  { id: "google/gemini-3.1-pro-preview", label: "Gemini 3.1 Pro Preview" },
];

function ensureDirs() {
  if (!fs.existsSync(CONFIG_DIR)) fs.mkdirSync(CONFIG_DIR, { recursive: true });
  if (!fs.existsSync(SESSIONS_DIR)) fs.mkdirSync(SESSIONS_DIR, { recursive: true });
}

export function loadConfig(): GianniConfig {
  ensureDirs();
  if (!fs.existsSync(CONFIG_FILE)) return { ...DEFAULTS };
  try {
    const raw = JSON.parse(fs.readFileSync(CONFIG_FILE, "utf-8"));
    return {
      ...DEFAULTS,
      ...raw,
      permissions: { ...DEFAULTS.permissions, ...(raw.permissions ?? {}) },
    };
  } catch {
    return { ...DEFAULTS };
  }
}

export function saveConfig(config: GianniConfig) {
  ensureDirs();
  fs.writeFileSync(CONFIG_FILE, JSON.stringify(config, null, 2));
}

export function setConfigValue(key: string, value: string) {
  const config = loadConfig();
  if (key === "model") config.model = value;
  else if (key === "apiKey") config.apiKey = value;
  else if (key === "permission.mode") {
    if (!["ask", "auto", "deny"].includes(value)) throw new Error(`mode must be ask, auto, or deny`);
    config.permissions.mode = value as "ask" | "auto" | "deny";
  } else {
    throw new Error(`Unknown config key: ${key}`);
  }
  saveConfig(config);
}

// session persistence

export interface Message {
  role: "user" | "assistant" | "tool";
  content: string | ToolResultContent[];
  tool_calls?: ToolCall[];
  tool_call_id?: string;
  name?: string;
}

export interface ToolCall {
  id: string;
  type: "function";
  function: { name: string; arguments: string };
}

export interface ToolResultContent {
  type: "tool_result";
  tool_use_id: string;
  content: string;
}

export interface Session {
  messages: Message[];
  updatedAt: number;
}

function sessionFile(pid: string): string {
  return path.join(SESSIONS_DIR, `${pid}.json`);
}

export function loadSession(pid: string): Session {
  ensureDirs();
  cleanOldSessions();
  const file = sessionFile(pid);
  if (!fs.existsSync(file)) return { messages: [], updatedAt: Date.now() };
  try {
    return JSON.parse(fs.readFileSync(file, "utf-8"));
  } catch {
    return { messages: [], updatedAt: Date.now() };
  }
}

export function saveSession(pid: string, session: Session) {
  ensureDirs();
  session.updatedAt = Date.now();
  fs.writeFileSync(sessionFile(pid), JSON.stringify(session, null, 2));
}

function cleanOldSessions() {
  if (!fs.existsSync(SESSIONS_DIR)) return;
  const cutoff = Date.now() - 24 * 60 * 60 * 1000;
  for (const f of fs.readdirSync(SESSIONS_DIR)) {
    const file = path.join(SESSIONS_DIR, f);
    try {
      const { updatedAt } = JSON.parse(fs.readFileSync(file, "utf-8"));
      if (updatedAt < cutoff) fs.unlinkSync(file);
    } catch {
      fs.unlinkSync(file);
    }
  }
}
