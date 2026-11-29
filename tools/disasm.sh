#!/bin/sh
# Decrypt a .sfm firmware file and disassemble it into 8051 assembly.
# Usage: tools/disasm.sh <input.sfm> <output_dir>
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
IN=${1:-}
OUT=${2:-}
if [ -z "$IN" ] || [ -z "$OUT" ]; then
    echo "usage: $0 <input.sfm> <output_dir>" >&2
    exit 2
fi
mkdir -p "$OUT"
python3 "$HERE/sfm_decrypt.py" "$IN" "$OUT/firmware.plaintext.hex" \
    --dump-header "$OUT/firmware.header.bin"
# Pure Intel HEX (strip @ and $ lines) for d52
awk 'substr($0,1,1)==":"' "$OUT/firmware.plaintext.hex" > "$OUT/firmware.hex"
cd "$OUT"
"$HERE/d52" -h -t -d -i -n firmware.hex
echo "decompiled → $OUT/firmware.d52 ($(wc -l < firmware.d52) lines)"
