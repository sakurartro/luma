#!/bin/sh
# Install the release command into ~/.local/bin (or $1).
set -e

repo="https://github.com/sakurartro/luma"
bin="luma"
dest="${1:-$HOME/.local/bin}"
case "$dest" in
    /*) ;;
    *) dest="$PWD/$dest" ;;
esac

for cmd in curl sha256sum; do
    if ! command -v "$cmd" >/dev/null 2>&1; then
        echo "Error: $cmd is required to download and verify the release." >&2
        exit 1
    fi
done

arch=$(uname -m)
if [ "$arch" != "x86_64" ]; then
    echo "Error: no build is published for architecture '$arch' yet (only x86_64)." >&2
    exit 1
fi

nixos=false
asset="$bin-$arch"
if grep -Eq '^ID=(nixos|"nixos"|'\''nixos'\'')$' /etc/os-release 2>/dev/null; then
    nixos=true
    asset="$asset-nixos"
    if ! command -v nix >/dev/null 2>&1; then
        echo "Error: nix is required to install Luma on NixOS." >&2
        exit 1
    fi
fi

if ! mkdir -p "$dest" || [ ! -w "$dest" ]; then
    echo "Error: cannot create or write to '$dest' (check permissions, or try a user-owned dir like ~/.local/bin)." >&2
    exit 1
fi

# The updater supplies the tag it checked. For a fresh install, resolve it here.
tag="${2:-}"
if [ -z "$tag" ]; then
    tag=$(curl -fsSLI -o /dev/null -w '%{url_effective}' "$repo/releases/latest") || tag=""
    tag="${tag##*/}"
fi
case "$tag" in
    *[!A-Za-z0-9._-]*|v|[!v]*|"")
        echo "Error: cannot resolve the latest release (check your network; releases are at $repo/releases)." >&2
        exit 1
        ;;
esac

tmp_dir=$(mktemp -d "$dest/.$bin.XXXXXXXX")
download="$tmp_dir/$asset"
tmp="$tmp_dir/$bin"
trap 'rm -f "$download" "$tmp"; rmdir "$tmp_dir"' EXIT
trap 'exit 1' HUP INT TERM

url="$repo/releases/download/$tag/$asset"
echo "Downloading $url"
if ! curl -fsSL "$url" -o "$download"; then
    echo "Error: could not download $asset for $tag. Check the release assets at $repo/releases." >&2
    exit 1
fi
if ! sum=$(curl -fsSL "$url.sha256"); then
    echo "Error: cannot download $url.sha256 to verify the binary." >&2
    exit 1
fi
expected="${sum%% *}"
actual=$(sha256sum < "$download")
actual="${actual%% *}"
if [ "$expected" != "$actual" ]; then
    echo "Error: checksum mismatch for $url (expected $expected, got $actual); nothing installed." >&2
    exit 1
fi

if "$nixos"; then
    # Keep a Nix out-link in place so the closure survives garbage collection.
    out_link="$dest/.luma-nix"
    if ! LUMA_RELEASE_FLAKE="github:sakurartro/luma/$tag" LUMA_RELEASE_BINARY="$download" \
        nix --extra-experimental-features 'nix-command flakes' build \
        --impure --out-link "$out_link" --expr '
            let
              release = builtins.getFlake (builtins.getEnv "LUMA_RELEASE_FLAKE");
              binary = builtins.path {
                path = builtins.getEnv "LUMA_RELEASE_BINARY";
                name = "luma-release-binary";
              };
            in release.lib.packageReleaseBinary binary
        '; then
        echo "Error: could not install the NixOS binary for $tag." >&2
        exit 1
    fi
    if [ ! -x "$out_link/bin/$bin" ]; then
        echo "Error: the Nix package for $tag does not provide an executable $bin." >&2
        exit 1
    fi
    ln -s ".luma-nix/bin/$bin" "$tmp"
else
    chmod 755 "$download"
    mv -fT "$download" "$tmp"
fi

# Replace the command atomically, including while an older binary is running.
mv -fT "$tmp" "$dest/$bin"
# Installs from before the rename: hotkeys still call luma_rust, keep it as a link.
if [ -e "$dest/luma_rust" ] || [ -L "$dest/luma_rust" ]; then
    ln -sfT "$bin" "$dest/luma_rust"
fi

echo "Installed: $dest/$bin"
if pgrep -x 'luma|luma_rust|[.]luma-wrapped' >/dev/null 2>&1; then
    echo "Note: Luma is still running. Quit it and start $dest/$bin again."
fi
case ":$PATH:" in
    *":$dest:"*) ;;
    *) echo "Note: $dest is not in PATH. Add it: export PATH=\"$dest:\$PATH\"" ;;
esac
echo "Next: bind a hotkey in your DE settings to: $bin --toggle"
