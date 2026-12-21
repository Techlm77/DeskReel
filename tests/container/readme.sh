#!/bin/sh
# Do what README.md says for Arch Linux and CachyOS, in a clean Arch container: install exactly the
# packages it names, build, and start the programs as far as that goes without a desktop. Needs the
# network. The commands are taken from the README itself, so the two cannot drift apart.
set -eu
root=$(cd "$(dirname "$0")/../.." && pwd)
exec nice docker run --rm --init --cpus 6 -m 5g -v "$root:/src:ro" archlinux:latest bash -euc '
    commands() { awk "/^   \`\`\`sh/{on=1;next} /^   \`\`\`/{on=0} on" /src/README.md | sed "s/^   //"; }
    install=$(commands | sed -n "/pacman/,/[^\\\\]$/p" | sed "s/^sudo //; s/--needed/--needed --noconfirm/")
    echo "== $install"
    pacman -Syu --noconfirm >/dev/null 2>&1
    eval "$install" >/tmp/install.log 2>&1 || { tail /tmp/install.log; exit 1; }
    git config --global --add safe.directory "*"
    git clone -q -b "$(git -C /src branch --show-current)" /src /tmp/DeskReel
    cd /tmp/DeskReel
    build=$(commands | grep "^cargo")
    echo "== $build"
    began=$(date +%s)
    eval "$build" 2>&1 | tail -1
    echo "built in $(( ($(date +%s) - began) / 60 )) minutes $(( ($(date +%s) - began) % 60 )) seconds"
    target/release/deskreel --version
    target/release/deskreel status 2>&1 || true
    ffmpeg -v error -f lavfi -i testsrc2=duration=1 -pix_fmt yuv420p /tmp/film.mp4 2>/dev/null &&
        LIBVA_DRIVER_NAME=none target/release/deskreel-player --check /tmp/film.mp4
    cargo test --release --locked 2>&1 | grep "test result" | sort | uniq -c
    echo "== all well"
'
