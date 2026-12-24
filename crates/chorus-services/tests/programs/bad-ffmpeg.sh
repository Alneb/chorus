#!/bin/sh
# Stands in for `ffmpeg … -i FILE … -f hash -` in the tag writer's tests (library_files/tests.rs).
# With a file `meanwhile` beside FILE, somebody writes into song.flac while the copy is compared, and
# every sound is the same; without it no two files sound the same.
file=$6
dir=$(dirname "$file")
if [ -e "$dir/meanwhile" ]; then
    case $file in *.tmp) printf x >> "$dir/song.flac" ;; esac
    file=same
fi
echo "SHA256=$(printf %s "$file" | sha256sum | cut -c1-64)"
