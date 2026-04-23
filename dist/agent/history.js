"use strict";
var __importDefault = (this && this.__importDefault) || function (mod) {
    return (mod && mod.__esModule) ? mod : { "default": mod };
};
Object.defineProperty(exports, "__esModule", { value: true });
exports.readShellHistory = readShellHistory;
const fs_1 = __importDefault(require("fs"));
const path_1 = __importDefault(require("path"));
const os_1 = __importDefault(require("os"));
function readShellHistory(maxLines = 50) {
    const shell = process.env.SHELL ?? "";
    const home = os_1.default.homedir();
    let file = "";
    let parser = defaultParser;
    if (shell.includes("zsh")) {
        file = path_1.default.join(home, ".zsh_history");
        parser = zshParser;
    }
    else if (shell.includes("fish")) {
        file = path_1.default.join(home, ".local", "share", "fish", "fish_history");
        parser = fishParser;
    }
    else {
        // bash and everything else
        file = path_1.default.join(home, ".bash_history");
    }
    if (!fs_1.default.existsSync(file))
        return "";
    try {
        const raw = fs_1.default.readFileSync(file, "utf-8");
        const commands = parser(raw).filter(Boolean).slice(-maxLines);
        return commands.join("\n");
    }
    catch {
        return "";
    }
}
function defaultParser(raw) {
    return raw.split("\n").map((l) => l.trim());
}
// zsh extended history: `: 1234567890:0;command`
function zshParser(raw) {
    return raw.split("\n").map((line) => {
        const match = line.match(/^:\s*\d+:\d+;(.*)$/);
        return match ? match[1].trim() : line.trim();
    });
}
// fish history yaml-ish: `- cmd: command\n  when: 1234`
function fishParser(raw) {
    const commands = [];
    for (const line of raw.split("\n")) {
        const match = line.match(/^- cmd:\s+(.+)$/);
        if (match)
            commands.push(match[1].trim());
    }
    return commands;
}
