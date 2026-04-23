# gianni-cli

A terminal AI agent powered by [OpenRouter](https://openrouter.ai). Ask questions, debug code, and run tasks directly from your shell — with full tool access and session memory.

## Features

- Talks to any model available on OpenRouter (100+ models, including free ones)
- Reads your shell history to understand context automatically
- Executes tools: read files, write files, run commands, fetch URLs
- Permission system with three modes: ask, auto, deny
- Session memory tied to the terminal process (24h TTL)
- Responds in whichever language you write in

## Requirements

- Node.js 18 or later
- An [OpenRouter API key](https://openrouter.ai/keys) (free tier available)

## Installation

```sh
curl -fsSL https://raw.githubusercontent.com/emqnuele/gianni-cli/main/install.sh | bash
```

Or manually:

```sh
git clone https://github.com/emqnuele/gianni-cli
cd gianni-cli
npm install
npm run build
npm install -g .
```

## Setup

```sh
gianni key set sk-or-YOUR_KEY_HERE
```

That's it. Config is stored in `~/.gianni/config.json`.

## Usage

```sh
gianni "why is my server not starting?"
gianni "refactor this function to use async/await"
gianni "what changed in the last 3 commits?"
```

Quotes are required for multi-word prompts.

## Commands

| Command | Description |
|---|---|
| `gianni "<prompt>"` | Send a prompt to the agent |
| `gianni model` | Show the current model |
| `gianni model set <id>` | Switch model |
| `gianni model list` | List suggested models |
| `gianni key set <key>` | Set your OpenRouter API key |
| `gianni key status` | Check if key is configured |
| `gianni config` | Show full config |
| `gianni config set <key> <value>` | Set a config value |

## Models

The default model is `moonshotai/kimi-k2.6`. Switch to any OpenRouter model ID:

```sh
gianni model set anthropic/claude-sonnet-4-5
gianni model set openai/gpt-oss-120b:free
gianni model set google/gemini-3.1-flash-lite-preview
```

Run `gianni model list` to see all suggested models.

## Permission Modes

Controls how the agent handles tool calls that modify your system.

| Mode | Behavior |
|---|---|
| `ask` | Prompt before write and execute operations (default) |
| `auto` | Execute everything without prompting |
| `deny` | Read-only mode, no writes or commands |

```sh
gianni config set permission.mode auto
gianni config set permission.mode deny
```

You can also grant auto mode mid-session by telling the agent: `"no restrictions"` or `"auto mode"`.

## Tools

The agent has access to four tools:

- `read_file` — reads a file from disk
- `write_file` — writes or overwrites a file
- `run_command` — executes a shell command in the current working directory
- `fetch_url` — fetches the content of a URL

## License

MIT
