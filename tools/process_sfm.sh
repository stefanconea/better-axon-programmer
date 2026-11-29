#!/bin/sh
# Full pipeline for one .sfm firmware file: copy it into firmware/original/,
# decrypt it, disassemble it, and park the outputs under firmware/{plaintext,disasm}/
# named after the input's basename (minus .sfm).
#
# Usage: tools/process_sfm.sh <input.sfm>
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
REPO=$(cd "$HERE/.." && pwd)
IN=${1:-}
if [ -z "$IN" ]; then
    echo "usage: $0 <input.sfm>" >&2
    exit 2
fi
BASE=$(basename "$IN" .sfm)
mkdir -p "$REPO/firmware/original" "$REPO/firmware/plaintext" "$REPO/firmware/disasm"
cp -n "$IN" "$REPO/firmware/original/$BASE.sfm" || true

PLAIN="$REPO/firmware/plaintext/$BASE.hex"
HEADER="$REPO/firmware/plaintext/$BASE.header.bin"
DISASM_DIR="$REPO/firmware/disasm/$BASE"
mkdir -p "$DISASM_DIR"

python3 "$HERE/sfm_decrypt.py" "$REPO/firmware/original/$BASE.sfm" "$PLAIN" --dump-header "$HEADER"

# Pure Intel HEX for d52 (strip @ and $ lines)
awk 'substr($0,1,1)==":"' "$PLAIN" > "$DISASM_DIR/firmware.hex"

# Disassemble
cd "$DISASM_DIR"
"$HERE/d52" -h -t -d -i -n firmware.hex >/dev/null

# Pull the header line (@...), erase-sector map ($...), embedded strings, version.
python3 - "$PLAIN" "$DISASM_DIR/firmware.hex" > "$DISASM_DIR/summary.txt" <<'PYEOF'
import sys, re
plain = open(sys.argv[1]).read()
hex_only = sys.argv[2]
lines = plain.splitlines()
header = next((L for L in lines if L.startswith('@')), '(none)')
erase = [L for L in lines if L.startswith('$')]
# Load the binary image to pull strings & footprint
mem = bytearray(0x4000)
lo, hi = 0xffff, 0
for L in open(hex_only):
    L=L.strip()
    if not L.startswith(':'): continue
    ln=int(L[1:3],16); ad=int(L[3:7],16); rt=int(L[7:9],16)
    if rt==0:
        for i in range(ln):
            mem[ad+i]=int(L[9+2*i:11+2*i],16)
        lo = min(lo, ad); hi = max(hi, ad+ln-1)

print('--- summary ---')
print(f'header line    : {header}')
print(f'erase sectors  : {" ".join(e[1:] for e in erase)}')
print(f'flash range    : 0x{lo:04X}..0x{hi:04X}  ({hi-lo+1} bytes)')
print()
print('--- embedded ASCII strings (len >= 5) ---')
i = lo
while i <= hi:
    if 32 <= mem[i] < 127:
        j = i
        while j <= hi and 32 <= mem[j] < 127:
            j += 1
        if j - i >= 5:
            print(f'  0x{i:04X}: {mem[i:j].decode("ascii")!r}')
        i = j
    else:
        i += 1
PYEOF

echo "=== processed $BASE ==="
cat "$DISASM_DIR/summary.txt"
echo
echo "disassembly: $DISASM_DIR/firmware.d52  ($(wc -l < "$DISASM_DIR/firmware.d52") lines)"
