#!/usr/bin/env node
"use strict";
var __importDefault = (this && this.__importDefault) || function (mod) {
    return (mod && mod.__esModule) ? mod : { "default": mod };
};
Object.defineProperty(exports, "__esModule", { value: true });
const commander_1 = require("commander");
const chalk_1 = __importDefault(require("chalk"));
const settings_js_1 = require("./config/settings.js");
const agent_js_1 = require("./agent/agent.js");
const program = new commander_1.Command();
program
    .name("gianni")
    .description("AI agent in your terminal")
    .version("1.0.0")
    .helpOption("-h, --help", "Show help")
    .addHelpCommand(false);
// main prompt command — gianni "<question>"
program
    .arguments("[prompt...]")
    .action(async (promptParts) => {
    if (!promptParts.length) {
        program.help();
        return;
    }
    const prompt = promptParts.join(" ");
    const config = (0, settings_js_1.loadConfig)();
    await (0, agent_js_1.runAgent)(prompt, config);
});
// help
program
    .command("help")
    .description("Show help")
    .action(() => {
    console.log(`
${chalk_1.default.bold("gianni")} — AI agent in your terminal

${chalk_1.default.bold("Usage:")}
  gianni ${chalk_1.default.cyan('"<domanda>"')}           ask a question (quotes required)

${chalk_1.default.bold("Commands:")}
  ${chalk_1.default.cyan("gianni model")}                show current model
  ${chalk_1.default.cyan("gianni model set <id>")}       change model
  ${chalk_1.default.cyan("gianni model list")}           list suggested models
  ${chalk_1.default.cyan("gianni key set <key>")}        set OpenRouter API key
  ${chalk_1.default.cyan("gianni key status")}           check API key status
  ${chalk_1.default.cyan("gianni config")}               show current config
  ${chalk_1.default.cyan("gianni config set <k> <v>")}   set a config value

${chalk_1.default.bold("Examples:")}
  gianni ${chalk_1.default.dim('"perché il mio server non parte?"')}
  gianni model set anthropic/claude-sonnet-4-5
  gianni key set sk-or-...

${chalk_1.default.bold("Permission modes:")}
  ask   prompt before every action (default)
  auto  execute everything without asking
  deny  read-only mode

  gianni config set permission.mode auto
`);
});
// model commands
const modelCmd = program.command("model").description("Manage AI model");
modelCmd
    .command("set <modelId>")
    .description("Change the active model")
    .action((modelId) => {
    (0, settings_js_1.setConfigValue)("model", modelId);
    console.log(chalk_1.default.green(`✓ Modello impostato: ${modelId}`));
});
modelCmd
    .command("list")
    .description("List suggested models")
    .action(() => {
    console.log(chalk_1.default.bold("\nModelli suggeriti:\n"));
    const config = (0, settings_js_1.loadConfig)();
    for (const m of settings_js_1.SUGGESTED_MODELS) {
        const active = m.id === config.model ? chalk_1.default.green(" ← attivo") : "";
        console.log(`  ${chalk_1.default.cyan(m.id)}${active}`);
        console.log(chalk_1.default.dim(`    ${m.label}`));
    }
    console.log();
});
modelCmd.action(() => {
    const config = (0, settings_js_1.loadConfig)();
    console.log(chalk_1.default.bold("Modello attivo: ") + chalk_1.default.cyan(config.model));
});
// key commands
const keyCmd = program.command("key").description("Manage OpenRouter API key");
keyCmd
    .command("set <apiKey>")
    .description("Set OpenRouter API key")
    .action((apiKey) => {
    (0, settings_js_1.setConfigValue)("apiKey", apiKey);
    console.log(chalk_1.default.green("✓ API key salvata."));
});
keyCmd
    .command("status")
    .description("Check if API key is configured")
    .action(() => {
    const config = (0, settings_js_1.loadConfig)();
    if (config.apiKey) {
        const masked = config.apiKey.slice(0, 8) + "..." + config.apiKey.slice(-4);
        console.log(chalk_1.default.green(`✓ API key configurata: ${masked}`));
    }
    else {
        console.log(chalk_1.default.red("✗ API key non configurata. Esegui: gianni key set <key>"));
    }
});
// config commands
const configCmd = program.command("config").description("Manage configuration");
configCmd
    .command("set <key> <value>")
    .description("Set a config value (keys: model, apiKey, permission.mode)")
    .action((key, value) => {
    try {
        (0, settings_js_1.setConfigValue)(key, value);
        console.log(chalk_1.default.green(`✓ ${key} = ${value}`));
    }
    catch (e) {
        console.error(chalk_1.default.red(e.message));
    }
});
configCmd.action(() => {
    const config = (0, settings_js_1.loadConfig)();
    console.log(chalk_1.default.bold("\nConfigurazione corrente:\n"));
    console.log(`  ${chalk_1.default.dim("model:")}           ${chalk_1.default.cyan(config.model)}`);
    const keyStatus = config.apiKey
        ? chalk_1.default.green(config.apiKey.slice(0, 8) + "...")
        : chalk_1.default.red("non configurata");
    console.log(`  ${chalk_1.default.dim("apiKey:")}          ${keyStatus}`);
    console.log(`  ${chalk_1.default.dim("permission.mode:")} ${chalk_1.default.cyan(config.permissions.mode)}`);
    console.log(`  ${chalk_1.default.dim("allowlist:")}       ${config.permissions.allowlist.join(", ")}`);
    console.log();
});
program.parse(process.argv);
