#!/usr/bin/env bash
set -e

REPO="https://github.com/emqnuele/gianni-cli"
INSTALL_DIR="$HOME/.gianni-cli"

check_node() {
  if ! command -v node &>/dev/null; then
    echo "error: Node.js is required. Install it from https://nodejs.org" >&2
    exit 1
  fi

  local version
  version=$(node --version | sed 's/v//' | cut -d. -f1)
  if [ "$version" -lt 18 ]; then
    echo "error: Node.js 18 or later is required (found $(node --version))" >&2
    exit 1
  fi
}

check_git() {
  if ! command -v git &>/dev/null; then
    echo "error: git is required" >&2
    exit 1
  fi
}

install() {
  check_node
  check_git

  echo "Installing gianni-cli..."

  if [ -d "$INSTALL_DIR" ]; then
    echo "Updating existing install at $INSTALL_DIR"
    git -C "$INSTALL_DIR" pull --quiet
  else
    git clone --quiet "$REPO" "$INSTALL_DIR"
  fi

  cd "$INSTALL_DIR"
  npm install --silent
  npm run build --silent
  npm install -g . --silent

  echo ""
  echo "gianni-cli installed."
  echo ""
  echo "Next step: set your OpenRouter API key"
  echo "  gianni key set sk-or-YOUR_KEY_HERE"
  echo ""
  echo "Get a free key at: https://openrouter.ai/keys"
}

install
