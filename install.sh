#!/usr/bin/env bash
# gianni installer
#   curl -fsSL https://raw.githubusercontent.com/emqnuele/gianni-cli/main/install.sh | bash
#
# Downloads the prebuilt binary of the latest release (checksum-verified),
# removes gianni 1.x (Node) if present, and falls back to building from
# source when no binary exists for this platform.
#
# Environment:
#   GIANNI_BIN_DIR   where to put the binary (default ~/.local/bin)
#   GIANNI_VERSION   a specific tag, e.g. v2.0.0 (default: latest)
set -euo pipefail

REPO="emqnuele/gianni-cli"
BIN_DIR="${GIANNI_BIN_DIR:-$HOME/.local/bin}"
VERSION="${GIANNI_VERSION:-}"

info() { printf '\033[38;2;232;122;88m●\033[0m %s\n' "$*"; }
ok() { printf '\033[38;2;134;196;120m✓\033[0m %s\n' "$*"; }
warn() { printf '\033[38;2;244;186;96m▲\033[0m %s\n' "$*"; }
fail() { printf '\033[38;2;232;86;76m✗\033[0m %s\n' "$*" >&2; exit 1; }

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

sha256() {
  if command -v sha256sum >/dev/null; then
    sha256sum "$1" | cut -d' ' -f1
  else
    shasum -a 256 "$1" | cut -d' ' -f1
  fi
}

download() { curl -fsSL --retry 3 "$1" -o "$2"; }

install_prebuilt() {
  local target base tmp name expected actual
  target="$(detect_target)" || return 1
  command -v curl >/dev/null || return 1
  if [ -n "${GIANNI_RELEASE_BASE:-}" ]; then
    base="$GIANNI_RELEASE_BASE" # testing / mirrors
  elif [ -n "$VERSION" ]; then
    base="https://github.com/${REPO}/releases/download/${VERSION}"
  else
    base="https://github.com/${REPO}/releases/latest/download"
  fi
  name="gianni-${target}.tar.gz"
  tmp="$(mktemp -d)"
  info "scarico gianni ${VERSION:-(ultima versione)} per ${target}…"
  if ! download "$base/$name" "$tmp/$name"; then
    rm -rf "$tmp"
    return 1
  fi
  if download "$base/SHA256SUMS" "$tmp/SHA256SUMS"; then
    expected="$(grep " \*\?${name}\$" "$tmp/SHA256SUMS" | cut -d' ' -f1 || true)"
    actual="$(sha256 "$tmp/$name")"
    [ -n "$expected" ] || fail "checksum di ${name} mancante nella release"
    [ "$expected" = "$actual" ] || fail "checksum non valido per ${name}: download corrotto, riprova"
    ok "checksum verificato"
  else
    warn "SHA256SUMS non disponibile: salto la verifica"
  fi
  tar xzf "$tmp/$name" -C "$tmp"
  mkdir -p "$BIN_DIR"
  install -m 755 "$tmp/gianni" "$BIN_DIR/gianni.new"
  mv -f "$BIN_DIR/gianni.new" "$BIN_DIR/gianni"
  rm -rf "$tmp"
}

install_from_source() {
  if ! command -v cargo >/dev/null; then
    fail "nessun binario precompilato per questa piattaforma e Rust non è installato.
  Installa Rust da https://rustup.rs e rilancia questo script."
  fi
  info "compilo gianni dai sorgenti (serve qualche minuto)…"
  if [ -n "$VERSION" ]; then
    cargo install --locked --git "https://github.com/${REPO}" --tag "$VERSION" --root "$(dirname "$BIN_DIR")" gianni
  else
    cargo install --locked --git "https://github.com/${REPO}" --root "$(dirname "$BIN_DIR")" gianni
  fi
}

# gianni 1.x was a Node package installed with `npm install -g` from a clone
# in ~/.gianni-cli. Its `gianni` would keep shadowing the new binary.
remove_v1() {
  local removed=0
  if command -v npm >/dev/null && npm ls -g --depth=0 gianni-cli >/dev/null 2>&1; then
    info "trovato gianni 1.x (Node): lo disinstallo"
    npm uninstall -g gianni-cli >/dev/null 2>&1 || warn "npm uninstall -g gianni-cli non riuscito: rimuovilo a mano"
    removed=1
  fi
  if [ -f "$HOME/.gianni-cli/package.json" ] && grep -q '"name": "gianni-cli"' "$HOME/.gianni-cli/package.json"; then
    rm -rf "$HOME/.gianni-cli"
    removed=1
  fi
  if [ "$removed" = 1 ]; then
    ok "gianni 1.x rimosso · configurazione e API key in ~/.gianni restano valide"
  fi
}

remove_v1
if ! install_prebuilt; then
  install_from_source
fi

ok "gianni $("$BIN_DIR/gianni" --version 2>/dev/null | awk '{print $2}') installato in $BIN_DIR/gianni"

hash -r 2>/dev/null || true
found="$(command -v gianni 2>/dev/null || true)"
case ":$PATH:" in
  *":$BIN_DIR:"*)
    if [ -n "$found" ] && [ "$found" != "$BIN_DIR/gianni" ]; then
      warn "nel PATH c'è un altro gianni prima di questo: $found"
      printf '  rimuovilo oppure metti %s prima nel PATH\n' "$BIN_DIR"
    fi
    ;;
  *)
    rc="$HOME/.$(basename "${SHELL:-bash}")rc"
    warn "$BIN_DIR non è nel PATH. Aggiungilo con:"
    printf '    echo '"'"'export PATH="%s:$PATH"'"'"' >> %s\n' "$BIN_DIR" "$rc"
    ;;
esac

if [ -f "$HOME/.gianni/config.json" ]; then
  printf '\n  già configurato: scrivi \033[1mgianni\033[0m per iniziare · \033[1mgianni update\033[0m per aggiornare\n\n'
else
  printf '\n  prossimo passo:  \033[1mgianni setup\033[0m   (API key, modello, integrazione shell, permessi)\n\n'
fi
