import chalk from "chalk";
import ora, { Ora } from "ora";
import { marked } from "marked";
import readline from "readline";

// eslint-disable-next-line @typescript-eslint/no-require-imports
const { markedTerminal } = require("marked-terminal");
marked.use(markedTerminal());

let spinner: Ora | null = null;

export function startSpinner(text = "gianni sta pensando...") {
  spinner = ora({ text: chalk.dim(text), color: "cyan" }).start();
}

export function stopSpinner() {
  if (spinner) {
    spinner.stop();
    spinner = null;
  }
}

export function printHeader(model: string) {
  const modelShort = model.split("/").pop()?.split(":")[0] ?? model;
  const W = process.stdout.columns || 80;
  const line = "━".repeat(W);
  const gap = " ".repeat(Math.max(1, W - 9 - modelShort.length));
  console.log(chalk.dim(line));
  console.log(chalk.bold("  gianni") + chalk.dim(gap + modelShort));
  console.log(chalk.dim(line));
  console.log();
}

export function printToken(token: string) {
  process.stdout.write(token);
}

export function printToolCall(name: string, arg: string) {
  process.stdout.write(chalk.cyan(`\n ◆ ${name}`) + chalk.dim(`  ${arg}`) + " ");
}

export function printToolSuccess() {
  process.stdout.write(chalk.green("✓\n"));
}

export function printToolError(msg: string) {
  process.stdout.write(chalk.red(`✗ ${msg}\n`));
}

export function printError(msg: string) {
  console.error(chalk.red(`\n✗ ${msg}`));
}

export function printInfo(msg: string) {
  console.log(chalk.dim(msg));
}

export function printSuccess(msg: string) {
  console.log(chalk.green(msg));
}

export function renderMarkdown(text: string): string {
  return marked(text) as string;
}

export async function promptApproval(
  toolName: string,
  display: string
): Promise<"yes" | "no" | "explain"> {
  stopSpinner();

  // INNER = chars between the │ borders = 50, TOTAL line = 52
  const INNER = 50;

  const truncated = display.length > 48 ? display.slice(0, 45) + "..." : display;

  // each line is built as plain text first so lengths are exact
  const titleSuffix = `─ ${toolName} `;
  const top    = `┌${titleSuffix}${"─".repeat(Math.max(0, INNER - titleSuffix.length))}┐`;
  const cont   = `│ ${truncated}${" ".repeat(49 - truncated.length)}│`;
  const empty  = `│${" ".repeat(INNER)}│`;
  // "[y] Esegui  [n] Rifiuta  [!] Spiega" = 35 visible chars, pad = 49-1-35 = 13
  const optsPad = " ".repeat(13);
  const bottom = `└${"─".repeat(INNER)}┘`;

  console.log();
  console.log(chalk.white(top));
  console.log(chalk.white(cont));
  console.log(chalk.white(empty));
  // options line: color only the key labels, build right border from plain count
  process.stdout.write(chalk.white("│ "));
  process.stdout.write(chalk.green("[y] Esegui") + "  ");
  process.stdout.write(chalk.red("[n] Rifiuta") + "  ");
  process.stdout.write(chalk.blue("[!] Spiega"));
  process.stdout.write(optsPad + chalk.white(" │\n"));
  console.log(chalk.white(bottom));
  process.stdout.write(chalk.bold("\n> "));

  return new Promise((resolve) => {
    if (process.stdin.isTTY) {
      process.stdin.setRawMode(true);
      process.stdin.resume();
      process.stdin.once("data", (buf) => {
        process.stdin.setRawMode(false);
        process.stdin.pause();
        const key = buf.toString().toLowerCase().trim();
        if (key === "y") {
          process.stdout.write(chalk.green("y\n"));
          resolve("yes");
        } else if (key === "!") {
          process.stdout.write(chalk.blue("!\n"));
          resolve("explain");
        } else {
          process.stdout.write(chalk.red("n\n"));
          resolve("no");
        }
      });
    } else {
      // non-TTY fallback (e.g. piped input)
      const rl = readline.createInterface({ input: process.stdin, terminal: false });
      rl.once("line", (line) => {
        rl.close();
        const k = line.trim().toLowerCase();
        if (k === "y") resolve("yes");
        else if (k === "!") resolve("explain");
        else resolve("no");
      });
    }
  });
}
