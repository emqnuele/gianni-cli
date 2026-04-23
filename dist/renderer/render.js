"use strict";
var __importDefault = (this && this.__importDefault) || function (mod) {
    return (mod && mod.__esModule) ? mod : { "default": mod };
};
Object.defineProperty(exports, "__esModule", { value: true });
exports.startSpinner = startSpinner;
exports.stopSpinner = stopSpinner;
exports.printHeader = printHeader;
exports.printToken = printToken;
exports.printToolCall = printToolCall;
exports.printToolSuccess = printToolSuccess;
exports.printToolError = printToolError;
exports.printError = printError;
exports.printInfo = printInfo;
exports.printSuccess = printSuccess;
exports.renderMarkdown = renderMarkdown;
exports.promptApproval = promptApproval;
const chalk_1 = __importDefault(require("chalk"));
const ora_1 = __importDefault(require("ora"));
const marked_1 = require("marked");
const readline_1 = __importDefault(require("readline"));
// eslint-disable-next-line @typescript-eslint/no-require-imports
const { markedTerminal } = require("marked-terminal");
marked_1.marked.use(markedTerminal());
let spinner = null;
function startSpinner(text = "gianni sta pensando...") {
    spinner = (0, ora_1.default)({ text: chalk_1.default.dim(text), color: "cyan" }).start();
}
function stopSpinner() {
    if (spinner) {
        spinner.stop();
        spinner = null;
    }
}
function printHeader(model) {
    const modelShort = model.split("/").pop()?.split(":")[0] ?? model;
    const line = "━".repeat(44);
    console.log(chalk_1.default.dim(line));
    console.log(chalk_1.default.bold("  gianni") + chalk_1.default.dim(" ".repeat(30 - modelShort.length) + modelShort));
    console.log(chalk_1.default.dim(line));
    console.log();
}
function printToken(token) {
    process.stdout.write(token);
}
function printToolCall(name, arg) {
    process.stdout.write(chalk_1.default.cyan(`\n ◆ ${name}`) + chalk_1.default.dim(`  ${arg}`) + " ");
}
function printToolSuccess() {
    process.stdout.write(chalk_1.default.green("✓\n"));
}
function printToolError(msg) {
    process.stdout.write(chalk_1.default.red(`✗ ${msg}\n`));
}
function printError(msg) {
    console.error(chalk_1.default.red(`\n✗ ${msg}`));
}
function printInfo(msg) {
    console.log(chalk_1.default.dim(msg));
}
function printSuccess(msg) {
    console.log(chalk_1.default.green(msg));
}
function renderMarkdown(text) {
    return (0, marked_1.marked)(text);
}
async function promptApproval(toolName, display) {
    stopSpinner();
    const width = Math.max(display.length + 4, 46);
    const pad = (s) => s + " ".repeat(Math.max(0, width - 2 - s.length));
    console.log();
    console.log(chalk_1.default.yellow("┌─ " + toolName + " " + "─".repeat(Math.max(0, width - toolName.length - 4)) + "┐"));
    console.log(chalk_1.default.yellow("│ ") + chalk_1.default.white(pad("  " + display)) + chalk_1.default.yellow(" │"));
    console.log(chalk_1.default.yellow("│ ") + chalk_1.default.dim(pad("")) + chalk_1.default.yellow(" │"));
    console.log(chalk_1.default.yellow("│ ") +
        chalk_1.default.green("[y] Esegui") +
        "  " +
        chalk_1.default.red("[n] Rifiuta") +
        "  " +
        chalk_1.default.blue("[!] Spiega") +
        chalk_1.default.yellow(" │"));
    console.log(chalk_1.default.yellow("└" + "─".repeat(width) + "┘"));
    process.stdout.write(chalk_1.default.bold("> "));
    return new Promise((resolve) => {
        const rl = readline_1.default.createInterface({ input: process.stdin, terminal: false });
        // handle single keypress without readline if tty
        if (process.stdin.isTTY) {
            rl.close();
            process.stdin.setRawMode(true);
            process.stdin.resume();
            process.stdin.once("data", (buf) => {
                process.stdin.setRawMode(false);
                process.stdin.pause();
                const key = buf.toString().toLowerCase();
                console.log(key === "y" ? chalk_1.default.green("y") : key === "!" ? chalk_1.default.blue("!") : chalk_1.default.red("n"));
                if (key === "y")
                    resolve("yes");
                else if (key === "!")
                    resolve("explain");
                else
                    resolve("no");
            });
        }
        else {
            rl.once("line", (line) => {
                rl.close();
                const k = line.trim().toLowerCase();
                if (k === "y")
                    resolve("yes");
                else if (k === "!")
                    resolve("explain");
                else
                    resolve("no");
            });
        }
    });
}
