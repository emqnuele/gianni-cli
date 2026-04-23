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
  const W = 44;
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

  // fixed inner width — avoids chalk escape code length issues
  const W = 50;
  const inner = W - 2; // space inside │ ... │

  const truncated = display.length > inner - 2
    ? display.slice(0, inner - 5) + "..."
    : display;

  const titlePad = "─".repeat(Math.max(0, W - toolName.length - 4));
  const displayPad = " ".repeat(Math.max(0, inner - truncated.length - 1));
  // options line visible length: "[y] Esegui  [n] Rifiuta  [!] Spiega" = 37 chars
  const optsPad = " ".repeat(Math.max(0, inner - 38));

  console.log();
  console.log(chalk.yellow(`┌─ ${toolName} ${titlePad}┐`));
  console.log(chalk.yellow("│ ") + chalk.white(truncated) + displayPad + chalk.yellow(" │"));
  console.log(chalk.yellow("│") + " ".repeat(W) + chalk.yellow("│"));
  console.log(
    chalk.yellow("│ ") +
    chalk.green("[y] Esegui") + "  " +
    chalk.red("[n] Rifiuta") + "  " +
    chalk.blue("[!] Spiega") +
    optsPad +
    chalk.yellow(" │")
  );
  console.log(chalk.yellow("└" + "─".repeat(W) + "┘"));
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
