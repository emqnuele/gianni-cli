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
  const line = "━".repeat(44);
  console.log(chalk.dim(line));
  console.log(chalk.bold("  gianni") + chalk.dim(" ".repeat(30 - modelShort.length) + modelShort));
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

  const width = Math.max(display.length + 4, 46);
  const pad = (s: string) => s + " ".repeat(Math.max(0, width - 2 - s.length));

  console.log();
  console.log(chalk.yellow("┌─ " + toolName + " " + "─".repeat(Math.max(0, width - toolName.length - 4)) + "┐"));
  console.log(chalk.yellow("│ ") + chalk.white(pad("  " + display)) + chalk.yellow(" │"));
  console.log(chalk.yellow("│ ") + chalk.dim(pad("")) + chalk.yellow(" │"));
  console.log(
    chalk.yellow("│ ") +
      chalk.green("[y] Esegui") +
      "  " +
      chalk.red("[n] Rifiuta") +
      "  " +
      chalk.blue("[!] Spiega") +
      chalk.yellow(" │")
  );
  console.log(chalk.yellow("└" + "─".repeat(width) + "┘"));
  process.stdout.write(chalk.bold("> "));

  return new Promise((resolve) => {
    const rl = readline.createInterface({ input: process.stdin, terminal: false });
    // handle single keypress without readline if tty
    if (process.stdin.isTTY) {
      rl.close();
      process.stdin.setRawMode(true);
      process.stdin.resume();
      process.stdin.once("data", (buf) => {
        process.stdin.setRawMode(false);
        process.stdin.pause();
        const key = buf.toString().toLowerCase();
        console.log(key === "y" ? chalk.green("y") : key === "!" ? chalk.blue("!") : chalk.red("n"));
        if (key === "y") resolve("yes");
        else if (key === "!") resolve("explain");
        else resolve("no");
      });
    } else {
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
