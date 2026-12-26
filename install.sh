#!/usr/bin/env bash
# Install the latest NodeTop release binary for Linux.
#   curl -fsSL https://raw.githubusercontent.com/maestroi/NodeTop/main/install.sh | bash
# Override the destination with PREFIX=/some/dir.
set -euo pipefail

REPO="maestroi/NodeTop"
# Root installs system-wide; everyone else gets ~/.local/bin.
if [ -z "${PREFIX:-}" ]; then
    if [ "$(id -u)" -eq 0 ]; then
        PREFIX="/usr/local/bin"
    else
        PREFIX="$HOME/.local/bin"
    fi
fi

case "$(uname -s)" in
    Linux) ;;
    *) echo "install.sh: only Linux is supported" >&2; exit 1 ;;
esac
case "$(uname -m)" in
    x86_64 | amd64) TARGET="x86_64-unknown-linux-gnu" ;;
    aarch64 | arm64) TARGET="aarch64-unknown-linux-gnu" ;;
    *) echo "install.sh: unsupported architecture: $(uname -m)" >&2; exit 1 ;;
esac

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

# Download to a file first: grepping a live pipe risks SIGPIPE under pipefail.
curl -fsSL -o "$TMP/release.json" "https://api.github.com/repos/$REPO/releases/latest"
TAG="$(sed -n 's/.*"tag_name": *"\([^"]*\)".*/\1/p' "$TMP/release.json" | head -n 1)"
[ -n "$TAG" ] || { echo "install.sh: could not determine latest release" >&2; exit 1; }

BASE="https://github.com/$REPO/releases/download/$TAG"
ASSET="nodetop-$TAG-$TARGET.tar.gz"

curl -fsSL -o "$TMP/$ASSET" "$BASE/$ASSET"
if command -v sha256sum >/dev/null 2>&1; then
    curl -fsSL -o "$TMP/$ASSET.sha256" "$BASE/$ASSET.sha256"
    (cd "$TMP" && sha256sum -c "$ASSET.sha256")
fi

tar -xzf "$TMP/$ASSET" -C "$TMP"
mkdir -p "$PREFIX"
install -m 755 "$TMP/nodetop-$TAG-$TARGET/nodetop" "$PREFIX/nodetop"
echo "Installed nodetop $TAG to $PREFIX/nodetop"
case ":$PATH:" in
    *":$PREFIX:"*) ;;
    *) echo "Note: $PREFIX is not on your PATH — add it to run 'nodetop' anywhere." ;;
esac
