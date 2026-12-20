#!/bin/sh
# Run something on a hidden desktop: an Arch container without network, without the session bus,
# the display or the sound of the person who uses this computer. Only the graphics cards' render
# nodes are shared, so that hardware decoding is real. At most six processors and 5 GB.
#
# usage: run.sh COMMAND...      (the repository is /src, read-only; tests/out is /out)
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
out=${DESKREEL_OUT:-$root/tests/out}
mkdir -p "$out"
docker image inspect deskreel-test:arch >/dev/null 2>&1 || nice docker build -t deskreel-test:arch "$here"
cards=
for node in /dev/dri/renderD*; do [ -e "$node" ] && cards="$cards --device $node"; done
# shellcheck disable=SC2086  # the list of devices is meant to be split
exec nice docker run --rm --init --network none --cpus 6 -m 5g --shm-size 1g --security-opt seccomp=unconfined $cards \
    -e XDG_RUNTIME_DIR=/tmp/run -e HOME=/home/tester -e PROGRAMS="${PROGRAMS:-/src/target/release}" \
    -v "$root:/src:ro" -v "$out:/out" \
    deskreel-test:arch sh -c 'mkdir -p -m 700 /tmp/run && exec "$@"' sh "$@"
