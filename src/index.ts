#!/usr/bin/env node

import { Command } from "commander";
import chalk from "chalk";
import {
  loadConfig,
  saveConfig,
  setConfigValue,
  SUGGESTED_MODELS,
} from "./config/settings.js";
import { runAgent } from "./agent/agent.js";

const program = new Command();

program
  .name("gianni")
  .description("AI agent in your terminal")
  .version("1.0.0")
  .helpOption("-h, --help", "Show help")
  .addHelpCommand(false);

// main prompt command — gianni "<question>"
program
  .arguments("[prompt...]")
  .action(async (promptParts: string[]) => {
    if (!promptParts.length) {
      program.help();
      return;
    }
    const prompt = promptParts.join(" ");
    const config = loadConfig();
    await runAgent(prompt, config);
  });

// help
program
  .command("help")
  .description("Show help")
  .action(() => {
    console.log(`
${chalk.bold("gianni")} — AI agent in your terminal

${chalk.bold("Usage:")}
  gianni ${chalk.cyan('"<domanda>"')}           ask a question (quotes required)

${chalk.bold("Commands:")}
  ${chalk.cyan("gianni model")}                show current model
  ${chalk.cyan("gianni model set <id>")}       change model
  ${chalk.cyan("gianni model list")}           list suggested models
  ${chalk.cyan("gianni key set <key>")}        set OpenRouter API key
  ${chalk.cyan("gianni key status")}           check API key status
  ${chalk.cyan("gianni config")}               show current config
  ${chalk.cyan("gianni config set <k> <v>")}   set a config value

${chalk.bold("Examples:")}
  gianni ${chalk.dim('"perché il mio server non parte?"')}
  gianni model set anthropic/claude-sonnet-4-5
  gianni key set sk-or-...

${chalk.bold("Permission modes:")}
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
  .action((modelId: string) => {
    setConfigValue("model", modelId);
    console.log(chalk.green(`✓ Modello impostato: ${modelId}`));
  });

modelCmd
  .command("list")
  .description("List suggested models")
  .action(() => {
    console.log(chalk.bold("\nModelli suggeriti:\n"));
    const config = loadConfig();
    for (const m of SUGGESTED_MODELS) {
      const active = m.id === config.model ? chalk.green(" ← attivo") : "";
      console.log(`  ${chalk.cyan(m.id)}${active}`);
      console.log(chalk.dim(`    ${m.label}`));
    }
    console.log();
  });

modelCmd.action(() => {
  const config = loadConfig();
  console.log(chalk.bold("Modello attivo: ") + chalk.cyan(config.model));
});

// key commands
const keyCmd = program.command("key").description("Manage OpenRouter API key");

keyCmd
  .command("set <apiKey>")
  .description("Set OpenRouter API key")
  .action((apiKey: string) => {
    setConfigValue("apiKey", apiKey);
    console.log(chalk.green("✓ API key salvata."));
  });

keyCmd
  .command("status")
  .description("Check if API key is configured")
  .action(() => {
    const config = loadConfig();
    if (config.apiKey) {
      const masked = config.apiKey.slice(0, 8) + "..." + config.apiKey.slice(-4);
      console.log(chalk.green(`✓ API key configurata: ${masked}`));
    } else {
      console.log(chalk.red("✗ API key non configurata. Esegui: gianni key set <key>"));
    }
  });

// config commands
const configCmd = program.command("config").description("Manage configuration");

configCmd
  .command("set <key> <value>")
  .description("Set a config value (keys: model, apiKey, permission.mode)")
  .action((key: string, value: string) => {
    try {
      setConfigValue(key, value);
      console.log(chalk.green(`✓ ${key} = ${value}`));
    } catch (e: unknown) {
      console.error(chalk.red((e as Error).message));
    }
  });

configCmd.action(() => {
  const config = loadConfig();
  console.log(chalk.bold("\nConfigurazione corrente:\n"));
  console.log(`  ${chalk.dim("model:")}           ${chalk.cyan(config.model)}`);
  const keyStatus = config.apiKey
    ? chalk.green(config.apiKey.slice(0, 8) + "...")
    : chalk.red("non configurata");
  console.log(`  ${chalk.dim("apiKey:")}          ${keyStatus}`);
  console.log(`  ${chalk.dim("permission.mode:")} ${chalk.cyan(config.permissions.mode)}`);
  console.log(`  ${chalk.dim("allowlist:")}       ${config.permissions.allowlist.join(", ")}`);
  console.log();
});

program.parse(process.argv);
