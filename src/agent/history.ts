import fs from "fs";
import path from "path";
import os from "os";

export function readShellHistory(maxLines = 50): string {
  const shell = process.env.SHELL ?? "";
  const home = os.homedir();

  let file = "";
  let parser: (raw: string) => string[] = defaultParser;

  if (shell.includes("zsh")) {
    file = path.join(home, ".zsh_history");
    parser = zshParser;
  } else if (shell.includes("fish")) {
    file = path.join(home, ".local", "share", "fish", "fish_history");
    parser = fishParser;
  } else {
    // bash and everything else
    file = path.join(home, ".bash_history");
  }

  if (!fs.existsSync(file)) return "";

  try {
    const raw = fs.readFileSync(file, "utf-8");
    const commands = parser(raw).filter(Boolean).slice(-maxLines);
    return commands.join("\n");
  } catch {
    return "";
  }
}

function defaultParser(raw: string): string[] {
  return raw.split("\n").map((l) => l.trim());
}

// zsh extended history: `: 1234567890:0;command`
function zshParser(raw: string): string[] {
  return raw.split("\n").map((line) => {
    const match = line.match(/^:\s*\d+:\d+;(.*)$/);
    return match ? match[1].trim() : line.trim();
  });
}

// fish history yaml-ish: `- cmd: command\n  when: 1234`
function fishParser(raw: string): string[] {
  const commands: string[] = [];
  for (const line of raw.split("\n")) {
    const match = line.match(/^- cmd:\s+(.+)$/);
    if (match) commands.push(match[1].trim());
  }
  return commands;
}
