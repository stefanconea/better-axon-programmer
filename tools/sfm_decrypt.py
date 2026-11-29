#!/usr/bin/env python3
"""Decrypt an Axon MAX MK2 Servo-Mode .sfm firmware file to plaintext.

Format (from firmware/spec/sfm_format.md):
  - first 16 bytes: opaque header (preserved by this script; see --dump-header)
  - rest: AES-128-CBC, PaddingMode.None
    key = bytes.fromhex("770BACD92801CE8A302DA210CD248D1F")
    iv  = b"\\x00" * 16

Uses the openssl binary (always available on macOS/Linux) so this script
has no third-party dependencies.
"""
from __future__ import annotations

import argparse
import pathlib
import subprocess
import sys

KEY_HEX = "770BACD92801CE8A302DA210CD248D1F"
IV_HEX  = "00000000000000000000000000000000"
HEADER_LEN = 16


def decrypt(src: pathlib.Path, dst: pathlib.Path, header_dst: pathlib.Path | None) -> None:
    raw = src.read_bytes()
    if len(raw) < HEADER_LEN + 16 or (len(raw) - HEADER_LEN) % 16:
        sys.exit(f"{src}: size {len(raw)} is not 16 + n*16 — not a valid .sfm?")
    header, payload = raw[:HEADER_LEN], raw[HEADER_LEN:]
    if header_dst is not None:
        header_dst.write_bytes(header)
    result = subprocess.run(
        [
            "openssl", "enc", "-d", "-aes-128-cbc", "-nopad",
            "-K", KEY_HEX, "-iv", IV_HEX,
        ],
        input=payload, capture_output=True, check=False,
    )
    if result.returncode != 0:
        sys.exit(f"openssl failed: {result.stderr.decode(errors='replace')}")
    dst.write_bytes(result.stdout)
    # Sanity check: should start with '@'
    if not result.stdout.startswith(b"@"):
        print(f"warning: plaintext does not start with '@' — got {result.stdout[:16]!r}",
              file=sys.stderr)


def main() -> None:
    p = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    p.add_argument("input", type=pathlib.Path, help=".sfm file to decrypt")
    p.add_argument("output", type=pathlib.Path, help="where to write the plaintext")
    p.add_argument("--dump-header", type=pathlib.Path, default=None,
                   help="also write the 16-byte original header here (for round-tripping)")
    args = p.parse_args()
    decrypt(args.input, args.output, args.dump_header)


if __name__ == "__main__":
    main()
