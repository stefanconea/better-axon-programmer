#!/bin/sh
# Rebuild tools/d52 from the upstream source, with the N76E003 SFR-name
# patch applied. The resulting binary is checked into tools/d52.
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
SRC=/tmp/d52-src
rm -rf "$SRC"
git clone --depth 1 https://github.com/jblang/d52.git "$SRC"
# Patch the SFR table with N76E003 names.
python3 - "$SRC/d52table.c" "$HERE/sfr_n76e003_patch.txt" <<'PYEOF'
import re, sys
src_path, patch_path = sys.argv[1], sys.argv[2]
src = open(src_path).read()
patch = open(patch_path).read().strip()
pat = re.compile(r'struct sfrentry sfr\[128\] = \{.*?\} ;', re.DOTALL)
new = pat.sub(patch, src, count=1)
assert new != src, 'SFR table in d52table.c was not replaced — did the upstream layout change?'
open(src_path, 'w').write(new)
PYEOF
cd "$SRC"
gcc -Wall -O2 -o d52 \
    d52.c common.c d52pass1.c d52pass2.c d52table.c analyze52.c analyze.c
cp d52 "$HERE/d52"
echo "built: $HERE/d52  (with N76E003 SFR names)"
