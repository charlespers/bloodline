#!/bin/sh
# Run on Linux x86_64 with a directory made by packaging/release.
set -eu
(cd "$1" && sha256sum -c SHA256SUMS)
for distro in archlinux:base ubuntu:22.04 fedora:latest; do
    echo "$distro"
    docker run --rm --network none --user 1001:1001 \
        -v "$(realpath "$1"):/dist:ro" -v "$PWD/tests/apart.sh:/apart:ro" "$distro" /apart sh -ec '
        export HOME=/tmp/test BLOODLINE_HOME=/tmp/state
        export PATH="$HOME/.local/bin:$PATH"
        sh /dist/install.sh /dist
        bloodline ws task.new "{\"title\":\"Installed\"}" | grep Installed
        mkdir /tmp/bad
        cp /dist/*-linux-x86_64.tar.gz /tmp/bad/
        cp /dist/SHA256SUMS /tmp/bad/
        for archive in /tmp/bad/*.tar.gz; do echo x >> "$archive"; done
        if sh /dist/install.sh /tmp/bad; then exit 1; fi
        bloodline ws task.list | grep Installed
        bloodline stop
    '
done
