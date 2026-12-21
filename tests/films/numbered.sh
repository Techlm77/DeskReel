#!/bin/sh
# Make a film that has each picture's number written on it as black and white blocks, so that any
# photograph of a screen says which picture it shows (read-number.py reads it).
#
# usage: numbered.sh OUT.mp4 WIDTHxHEIGHT FRAMERATE SECONDS [ffmpeg's encoder options]
set -eu
out=$1 size=$2 rate=$3 seconds=$4
shift 4
[ $# -gt 0 ] || set -- -c:v libx264 -preset veryfast -pix_fmt yuv420p

# the number is 12 blocks wide, lowest bit first, across the middle of the picture; a white and a
# black block before it show where it begins and that the picture is not turned or mirrored
blocks="drawbox=x=iw/16:y=ih*7/16:w=iw/16:h=ih/8:color=white:t=fill,drawbox=x=iw*2/16:y=ih*7/16:w=iw/16:h=ih/8:color=black:t=fill"
bit=0
while [ $bit -lt 12 ]; do
    step=$((1 << bit))
    blocks="$blocks,drawbox=x=iw*$((bit + 3))/16:y=ih*7/16:w=iw/16:h=ih/8:color=black:t=fill"
    blocks="$blocks,drawbox=x=iw*$((bit + 3))/16:y=ih*7/16:w=iw/16:h=ih/8:color=white:t=fill:enable='eq(mod(floor(n/$step),2),1)'"
    bit=$((bit + 1))
done
exec ffmpeg -v error -y -f lavfi -i "testsrc2=size=$size:rate=$rate:duration=$seconds" -vf "$blocks" \
    -color_primaries bt709 -color_trc bt709 -colorspace bt709 "$@" -movflags +faststart "$out"
