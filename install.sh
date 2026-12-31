#!/bin/sh
# Run as yourself. For an offline install give the folder containing the release files.
set -eu
install_bloodline() {
    version=0.4.0
    case $(uname -s) in
        Linux) os=linux ;;
        Darwin) os=macos ;;
        *) echo 'Bloodline needs Linux or macOS.' >&2; exit 1 ;;
    esac
    case $(uname -m) in
        x86_64) arch=x86_64 ;;
        aarch64|arm64) arch=arm64 ;;
        *) echo 'Bloodline needs x86_64 or arm64.' >&2; exit 1 ;;
    esac
    bin=${HOME:?}/.local/bin
    mkdir -p "$bin"
    tmp=$(mktemp -d "$bin/.bloodline.XXXXXXXX")
    trap 'rm -rf "$tmp"' EXIT
    trap 'exit 1' INT TERM HUP
    from=${1:-}
    get() {
        if [ -n "$from" ]; then
            cp "$from/$1" "$tmp/$1"
        else
            curl -qfsSL --proto '=https' --retry 2 -o "$tmp/$1" \
                "https://github.com/charlespers/bloodline/releases/download/v$version/$1"
        fi
    }
    file=bloodline-$version-$os-$arch.tar.gz
    get SHA256SUMS
    get "$file"
    want=$(awk -v f="$file" '$2 == f {print $1}' "$tmp/SHA256SUMS")
    digest() {
        if command -v sha256sum >/dev/null; then sha256sum; else shasum -a 256; fi
    }
    got=$(digest < "$tmp/$file")
    if [ "$want" != "${got%% *}" ]; then
        echo 'Wrong checksum. Nothing installed.' >&2
        exit 1
    fi
    tar -xzOf "$tmp/$file" bloodline > "$tmp/bloodline"
    chmod 755 "$tmp/bloodline"
    [ "$("$tmp/bloodline" --version)" = "bloodline $version" ]
    if [ -L "$bin/bloodline" ] || { [ -e "$bin/bloodline" ] && [ ! -x "$bin/bloodline" ]; }; then
        echo "$bin/bloodline is a link or not executable. Move it first." >&2
        exit 1
    fi
    [ ! -d "$bin/bloodline" ]
    if [ -f "$bin/bloodline" ]; then
        # Copy, don't move: Linux must report the running daemon's image as deleted.
        if [ "$(digest < "$tmp/bloodline")" = "$(digest < "$bin/bloodline")" ]; then
            echo "Already installed: bloodline $version."
            return
        fi
        cp "$bin/bloodline" "$tmp/previous"
        chmod 700 "$tmp/previous"
        [ ! -d "$bin/.bloodline.previous" ]
        mv -f "$tmp/previous" "$bin/.bloodline.previous"
    fi
    mv -f "$tmp/bloodline" "$bin/bloodline"
    echo "Installed bloodline $version in $bin."
    if [ "$(command -v bloodline || :)" != "$bin/bloodline" ]; then
        echo "Run: export PATH=\"\$HOME/.local/bin:\$PATH\""
    fi
    echo 'Check the browser with: bloodline doctor'
    if [ "$os" = linux ]; then echo 'For the Chrome panel run: bloodline setup'; fi
}
install_bloodline "$@"
