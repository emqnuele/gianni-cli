# gianni

**An AI agent that lives in your terminal.** Ask, debug, refactor, run things: gianni reads your project, sees which commands just failed, edits files with reviewable diffs, runs commands and scripts, and checks its own work. Written in Rust: it starts in ~2 ms and adds a few milliseconds per turn on top of the model.

Works with any model on [OpenRouter](https://openrouter.ai) (free ones included) or any OpenAI-compatible endpoint (Ollama, LM Studio, vLLM, …).

![gianni fixing a failing test suite](docs/screenshots/session.png)

<details><summary>themes, settings, costs, v1 → v2</summary>

![themes](docs/screenshots/themes.png)

![settings](docs/screenshots/settings.png)

![cost and context](docs/screenshots/cost.png)


![before and after](docs/screenshots/before-after.png)

</details>

## Install

macOS / Linux:

```sh
curl -fsSL https://raw.githubusercontent.com/emqnuele/gianni-cli/main/install.sh | bash
gianni setup
```

Windows (PowerShell):

```powershell
irm https://raw.githubusercontent.com/emqnuele/gianni-cli/main/install.ps1 | iex
gianni setup
```

The installers download the prebuilt binary of the latest [release](https://github.com/emqnuele/gianni-cli/releases) (Linux and macOS on x86_64/arm64, Windows x86_64), verify its SHA-256 checksum and put it in `~/.local/bin` (`%LOCALAPPDATA%\gianni\bin` on Windows). Without a prebuilt binary for your platform, `install.sh` builds from source with Cargo. Pin a version with `GIANNI_VERSION=v2.0.0`, change the folder with `GIANNI_BIN_DIR`.

From source:

```sh
cargo install --locked --git https://github.com/emqnuele/gianni-cli gianni
```

`gianni setup` asks for your [OpenRouter key](https://openrouter.ai/keys) (hidden input, never in your shell history), checks it, lets you pick a model from the live catalog, installs the shell integration and sets the permission mode.

### Updating

```sh
gianni update
```

downloads the latest release for your platform, verifies the checksum and replaces the binary in place. Once a day gianni checks for a new version in the background and tells you at startup (`GIANNI_NO_UPDATE_CHECK=1` or `gianni config set updateCheck false` to turn it off).

### Coming from gianni 1.x (Node)

Just run the installer: it uninstalls the old npm package (`gianni-cli`) and its clone in `~/.gianni-cli`, and warns you if another `gianni` still comes first in your `PATH`. Your `~/.gianni/config.json` (API key, model, permission mode) is read as-is. The 1.x source is kept at the [`v1.0.0`](https://github.com/emqnuele/gianni-cli/releases/tag/v1.0.0) tag.

## Usage

```sh
gianni                                   # interactive chat
gianni "why is my server not starting?"  # one shot, back to the shell
gianni fix                               # re-run the last failed command and fix it
git diff | gianni "write the commit message"
gianni "explain @src/main.rs"            # attach files with @
gianni -y "upgrade deps and run the tests"
```

One-shot answers continue the same conversation on the next `gianni` call from the same terminal, so you can follow up naturally. `gianni -c` resumes the latest conversation from any terminal, `gianni -n` starts fresh.

### Interactive chat

- multi-line input box with history (`↑`/`↓`), `\` + Enter / Alt+Enter / Ctrl+J for new lines, bracketed paste
- `/` opens the command menu (it scrolls, and matches names and descriptions: `/spesa`, `/priv`), `@` completes file paths, `!cmd` runs a shell command and feeds its output into the next message
- pickers (`/model`, `/resume`) are type-to-search: start typing and the list filters live; `/model opus` opens it already filtered
- Shift+Tab cycles permission modes, Ctrl+C interrupts the agent (twice on an empty prompt exits)

| Command | |
|---|---|
| `/model [id]` | switch model (picker if no id) |
| `/mode [ask\|edits\|auto\|read-only]` | permission mode |
| `/undo` | revert the files changed in the last turn |
| `/fix` | analyze and fix the last failed shell command |
| `/compact [focus]` | summarize the conversation to free context |
| `/context` | context in use vs. the model's window, with the auto-compaction mark |
| `/cost` | spend this session (per model), and your OpenRouter usage today/week/month and remaining credit |
| `/status` | model, permissions, context, spend and settings at a glance |
| `/budget [$\|off]` | spending cap for this session: gianni asks before going past it |
| `/autocompact [%\|off]` | compact the conversation automatically past this % of the context |
| `/settings` | settings panel with a live preview |
| `/theme [name]` | switch theme |
| `/resume` | pick up an earlier conversation (searchable) |
| `/privacy` | what the model will see next, which secrets stay on your machine |
| `/init` | generate a `GIANNI.md` with project instructions |
| `/copy` | copy the last answer to the clipboard (OSC 52, works over SSH) |
| `/think` | show/hide model reasoning |
| `/clear` | new conversation |

### Always know what you're spending

While gianni works, the spinner shows the context in use (`━━──── 42k/200k`) and the money spent by this answer and by the whole session (`+$0.012 → $0.084`). Back at the prompt, the status line keeps the context meter, the session total and, with OpenRouter, your remaining credit. Costs come straight from OpenRouter; for other providers they are estimated from the live price list (marked `~`). Local models show as free.

### Looks

Six themes (`mediterraneo`, `amalfi`, `vesuvio`, `laguna`, `latte` for light terminals, `carbone`), a pixel wordmark lit by a Bayer-dithered sunset and mirrored on the water, four spinners (`cometa`, `onda`, `pixel`, `punti`), dithered meters and rules. Everything is configurable in `/settings` (or `gianni settings`) with a live preview: animations, dither, compact tool cards, the per-answer summary, desktop notifications when a long task finishes, syntax theme.

## What the agent knows

Every message carries a compact, fresh context block:

- **your recent shell commands with exit codes and directory** (with the shell integration; otherwise your history file): the command text only, never its output or your environment
- git branch, changed files, recent commits
- OS, shell, available interpreters, project type, manifest scripts, Makefile targets, directory layout
- project instructions from `GIANNI.md`, `AGENTS.md`, `CLAUDE.md`, `.cursorrules` (plus a global `~/.gianni/GIANNI.md`)
- anything piped on stdin and every `@file` you mention

The stable part of the context lives in the system prompt so providers can cache it (with explicit cache breakpoints for Anthropic models).

### Shell integration

```sh
eval "$(gianni init zsh)"     # ~/.zshrc
eval "$(gianni init bash)"    # ~/.bashrc
gianni init fish | source     # ~/.config/fish/config.fish
```

(`gianni setup` does this for you.) It logs each command, exit code and cwd to `~/.gianni/shell/`, so "why did that fail?" just works.

## Secrets stay on your machine

Everything gianni sends to the model goes through one filter first: tool output, files it reads, piped stdin, `@` attachments, your shell history, project instruction files and your own message. Credentials become placeholders like `[REDACTED:3f9a1c]`:

- **known formats**: OpenAI / Anthropic / OpenRouter keys, GitHub and GitLab tokens, Slack, Stripe, AWS, Google, npm, PyPI, Hugging Face, Groq, xAI, SendGrid, JWTs, private key blocks, credentials in URLs, `Authorization` headers, `--token`/`--password` flags;
- **named values**: `PASSWORD=…`, `"apiKey": "…"`, `token: …`, and every value of a `.env` file (harmless ones like ports, booleans and plain URLs stay readable);
- **exact values** of your secret-looking environment variables (`*_KEY`, `*_TOKEN`, `*_SECRET`, …) and of gianni's own API key, whatever their format.

The same secret always gets the same placeholder, so the model can still reason about "the key on line 4". If it writes a placeholder into a file (`edit_file`/`write_file`), gianni restores the real value locally: it can edit your `.env` without ever seeing it. Sessions saved in `~/.gianni/sessions` hold the placeholders, not the secrets. Each tool card says how many values were hidden (`🔒 2 segreti oscurati`).

Some things always need a human, in every mode including `auto`:

- reading credential files: `.env*`, `~/.ssh`, `~/.aws`, `~/.kube`, `~/.docker`, `~/.config/gh`, `*.pem`, `*.key`, `.netrc`, `.npmrc`, `.pypirc`, `credentials*`, `terraform.tfstate`, …;
- commands that print secrets: `env`, `printenv`, `export -p`, `set`, `echo $SOME_TOKEN`, `cat .env`, `gh auth token`, `aws configure get`, `security find-generic-password`, `gcloud auth print-access-token`, `kubectl config view --raw`, …;
- scripts that dump the environment (`print(os.environ)`, `console.log(process.env)`) or open credential files.

The shell hook keeps its logs owner-only (`0600`), and a command typed with a leading space is never logged (zsh and fish; bash follows `HISTCONTROL=ignorespace`). `/privacy` shows the exact context block the model will get next.

## Tools

| Tool | |
|---|---|
| `read_file` | numbered lines, ranges, several files per call, binary detection |
| `list_dir`, `find_files`, `grep` | gitignore-aware, parallel regex search |
| `edit_file` | exact multi-edit replacements, atomic, CRLF-safe, shows a diff |
| `write_file` | create/overwrite with diff preview |
| `run_command` | live output, timeouts that kill the whole process tree, background mode for servers |
| `run_code` | run a Python/JS/TS/bash/Ruby/Perl/PHP script: many operations in a single step |
| `fetch_url`, `web_search` | readable pages, pagination, DuckDuckGo search |
| `todo_write` | visible plan for multi-step tasks |

Independent read-only calls run in parallel. Every file change is checkpointed: `/undo` or `gianni undo` restores it.

## Permissions

| Mode | |
|---|---|
| `ask` (default) | asks before edits, commands and page fetches; read-only commands run freely |
| `edits` | applies file edits, asks for commands |
| `auto` | does everything (`-y`) |
| `read-only` | can't modify anything (`-r`) |

Approvals show the exact diff or command and offer *yes*, *yes for this kind of action for the rest of the session*, or *no + tell gianni what to do instead*. Shell commands are parsed (pipes, `&&`, `;`, redirections, substitutions), so an allowlisted `cat` can't smuggle in `; rm -rf ~`. Destructive commands (`rm -rf ~`, `sudo`, force pushes, `curl | sh`, `DROP TABLE`, …) always need explicit confirmation, even in auto mode. When there is no terminal to ask on, gianni refuses instead of acting.

## Configuration

```sh
gianni model pick                  # type-to-search picker
gianni model list                  # recommendations from the live ranking
gianni model search claude        # live model list with context size and price
gianni model set anthropic/claude-sonnet-4.5
gianni config set mode edits
gianni config set reasoning high  # for reasoning models
gianni config set baseUrl http://localhost:11434/v1   # Ollama or any OpenAI-compatible API
gianni config                      # show everything
gianni settings                    # interactive panel with live preview
gianni theme vesuvio
gianni cost                        # OpenRouter usage and remaining credit
```

No model id is hardcoded anywhere. The picker (`/model`, `gianni model pick`, and right after you enter your key) is built from live data: OpenRouter's ranking of the most used models for programming, the newest releases from the labs in that ranking, and the best free models, with prices and context sizes. Type to search the whole catalog. On a fresh install gianni starts with the top of that ranking and tells you so. With other providers (OpenAI, Ollama, any OpenAI-compatible server) the list comes from their own `/models`. `gianni model set opus` accepts a search too.

Keys: `model`, `apiKey`, `mode`, `baseUrl`, `reasoning`, `showReasoning`, `historyLines`, `maxSteps`, `smallModel` (cheaper model for compaction), `autoCompact`, `budget`, `temperature`, `theme`, `banner`, `spinner`, `codeTheme`, `animations`, `dither`, `compact`, `footer`, `notify`, `allow` / `deny` (extra command prefixes). Environment: `OPENROUTER_API_KEY` / `GIANNI_API_KEY`, `GIANNI_MODEL`, `GIANNI_BASE_URL`, `GIANNI_THEME`, `GIANNI_PROVIDER` (e.g. `openrouter` behind a proxy), `GIANNI_HOME`, `NO_COLOR`.

Config lives in `~/.gianni/config.json` (written with `0600` permissions); configs from gianni 1.x are read as-is.

## Development

```sh
cargo test           # unit + end-to-end tests against a mock API server
cargo build --release
```

## License

MIT
