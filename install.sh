#!/usr/bin/env bash
# gianni installer: downloads a prebuilt binary, falls back to building from source.
set -euo pipefail

REPO="emqnuele/gianni-cli"
BIN_DIR="${GIANNI_BIN_DIR:-$HOME/.local/bin}"

info() { printf '\033[36m●\033[0m %s\n' "$*"; }
fail() { printf '\033[31m✗\033[0m %s\n' "$*" >&2; exit 1; }

detect_target() {
  local os arch
  os="$(uname -s)"
  arch="$(uname -m)"
  case "$arch" in
    x86_64 | amd64) arch="x86_64" ;;
    arm64 | aarch64) arch="aarch64" ;;
    *) return 1 ;;
  esac
  case "$os" in
    Linux) echo "${arch}-unknown-linux-gnu" ;;
    Darwin) echo "${arch}-apple-darwin" ;;
    *) return 1 ;;
  esac
}

install_prebuilt() {
  local target url tmp
  target="$(detect_target)" || return 1
  command -v curl >/dev/null || return 1
  url="https://github.com/${REPO}/releases/latest/download/gianni-${target}.tar.gz"
  tmp="$(mktemp -d)"
  info "scarico gianni per ${target}…"
  if ! curl -fsSL "$url" -o "$tmp/gianni.tar.gz"; then
    rm -rf "$tmp"
    return 1
  fi
  tar xzf "$tmp/gianni.tar.gz" -C "$tmp"
  mkdir -p "$BIN_DIR"
  install -m 755 "$tmp/gianni" "$BIN_DIR/gianni"
  rm -rf "$tmp"
}

install_from_source() {
  if ! command -v cargo >/dev/null; then
    fail "nessun binario precompilato per questa piattaforma e Rust non è installato.
  Installa Rust da https://rustup.rs e rilancia questo script."
  fi
  info "compilo gianni dai sorgenti (serve circa un minuto)…"
  cargo install --locked --git "https://github.com/${REPO}" --root "$(dirname "$BIN_DIR")" gianni
}

if ! install_prebuilt; then
  install_from_source
fi

info "gianni installato in $BIN_DIR/gianni"
case ":$PATH:" in
  *":$BIN_DIR:"*) ;;
  *) printf '\n  aggiungi %s al PATH, ad esempio:\n    echo '"'"'export PATH="%s:$PATH"'"'"' >> ~/.%src\n' "$BIN_DIR" "$BIN_DIR" "$(basename "${SHELL:-bash}")" ;;
esac
printf '\n  prossimo passo:  \033[1mgianni setup\033[0m   (API key, integrazione shell, permessi)\n\n'
