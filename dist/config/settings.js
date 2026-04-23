"use strict";
var __importDefault = (this && this.__importDefault) || function (mod) {
    return (mod && mod.__esModule) ? mod : { "default": mod };
};
Object.defineProperty(exports, "__esModule", { value: true });
exports.SUGGESTED_MODELS = void 0;
exports.loadConfig = loadConfig;
exports.saveConfig = saveConfig;
exports.setConfigValue = setConfigValue;
exports.loadSession = loadSession;
exports.saveSession = saveSession;
const fs_1 = __importDefault(require("fs"));
const path_1 = __importDefault(require("path"));
const os_1 = __importDefault(require("os"));
const CONFIG_DIR = path_1.default.join(os_1.default.homedir(), ".gianni");
const CONFIG_FILE = path_1.default.join(CONFIG_DIR, "config.json");
const SESSIONS_DIR = path_1.default.join(CONFIG_DIR, "sessions");
const DEFAULTS = {
    model: "google/gemma-3-27b-it:free",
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
exports.SUGGESTED_MODELS = [
    { id: "google/gemma-3-27b-it:free", label: "Gemma 3 27B (free, default)" },
    { id: "anthropic/claude-sonnet-4-5", label: "Claude Sonnet 4.5" },
    { id: "openai/gpt-4o", label: "GPT-4o" },
    { id: "google/gemini-2.5-pro", label: "Gemini 2.5 Pro" },
    { id: "meta-llama/llama-3.3-70b-instruct:free", label: "Llama 3.3 70B (free)" },
];
function ensureDirs() {
    if (!fs_1.default.existsSync(CONFIG_DIR))
        fs_1.default.mkdirSync(CONFIG_DIR, { recursive: true });
    if (!fs_1.default.existsSync(SESSIONS_DIR))
        fs_1.default.mkdirSync(SESSIONS_DIR, { recursive: true });
}
function loadConfig() {
    ensureDirs();
    if (!fs_1.default.existsSync(CONFIG_FILE))
        return { ...DEFAULTS };
    try {
        const raw = JSON.parse(fs_1.default.readFileSync(CONFIG_FILE, "utf-8"));
        return {
            ...DEFAULTS,
            ...raw,
            permissions: { ...DEFAULTS.permissions, ...(raw.permissions ?? {}) },
        };
    }
    catch {
        return { ...DEFAULTS };
    }
}
function saveConfig(config) {
    ensureDirs();
    fs_1.default.writeFileSync(CONFIG_FILE, JSON.stringify(config, null, 2));
}
function setConfigValue(key, value) {
    const config = loadConfig();
    if (key === "model")
        config.model = value;
    else if (key === "apiKey")
        config.apiKey = value;
    else if (key === "permission.mode") {
        if (!["ask", "auto", "deny"].includes(value))
            throw new Error(`mode must be ask, auto, or deny`);
        config.permissions.mode = value;
    }
    else {
        throw new Error(`Unknown config key: ${key}`);
    }
    saveConfig(config);
}
function sessionFile(pid) {
    return path_1.default.join(SESSIONS_DIR, `${pid}.json`);
}
function loadSession(pid) {
    ensureDirs();
    cleanOldSessions();
    const file = sessionFile(pid);
    if (!fs_1.default.existsSync(file))
        return { messages: [], updatedAt: Date.now() };
    try {
        return JSON.parse(fs_1.default.readFileSync(file, "utf-8"));
    }
    catch {
        return { messages: [], updatedAt: Date.now() };
    }
}
function saveSession(pid, session) {
    ensureDirs();
    session.updatedAt = Date.now();
    fs_1.default.writeFileSync(sessionFile(pid), JSON.stringify(session, null, 2));
}
function cleanOldSessions() {
    if (!fs_1.default.existsSync(SESSIONS_DIR))
        return;
    const cutoff = Date.now() - 24 * 60 * 60 * 1000;
    for (const f of fs_1.default.readdirSync(SESSIONS_DIR)) {
        const file = path_1.default.join(SESSIONS_DIR, f);
        try {
            const { updatedAt } = JSON.parse(fs_1.default.readFileSync(file, "utf-8"));
            if (updatedAt < cutoff)
                fs_1.default.unlinkSync(file);
        }
        catch {
            fs_1.default.unlinkSync(file);
        }
    }
}
