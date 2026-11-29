#!/usr/bin/env python3
"""Encrypt a plaintext Axon MK2 firmware image back into a .sfm file.

Round trip of sfm_decrypt.py. Appends '\\n' bytes to the plaintext until it
is a multiple of 16 bytes, then AES-128-CBC encrypts with the same key/IV
and prepends a 16-byte header. By default the header is the exact header
captured from the original .sfm (passed via --header), so the stock stock
Axon Software MK2 flasher sees a byte-for-byte compatible container.

If --header is not given, the header defaults to the recovered value
`E4 4D 6B EE 80 05 72 A1 99 F3 0B 27 C8 C9 EE 10` from the sample we have.
Please verify with your own hardware before relying on that default.
"""
from __future__ import annotations

import argparse
import pathlib
import subprocess
import sys

KEY_HEX = "770BACD92801CE8A302DA210CD248D1F"
IV_HEX  = "00000000000000000000000000000000"
HEADER_LEN = 16
DEFAULT_HEADER = bytes.fromhex("E44D6BEE800572A199F30B27C8C9EE10")


def encrypt(src: pathlib.Path, dst: pathlib.Path, header: bytes) -> None:
    if len(header) != HEADER_LEN:
        sys.exit(f"header must be exactly {HEADER_LEN} bytes, got {len(header)}")
    plaintext = src.read_bytes()
    # Pad with NUL bytes to a 16-byte boundary. The stock flasher's parser
    # tokenizes on CR/LF and ignores NULs; the original firmware we
    # reverse-engineered uses this same NUL tail padding after the Intel-HEX
    # EOF record (":00000001FF\r\n" followed by zeros).
    if plaintext and not plaintext.endswith((b"\n", b"\r", b"\x00")):
        plaintext += b"\r\n"
    pad = (-len(plaintext)) % 16
    plaintext += b"\x00" * pad
    result = subprocess.run(
        [
            "openssl", "enc", "-e", "-aes-128-cbc", "-nopad",
            "-K", KEY_HEX, "-iv", IV_HEX,
        ],
        input=plaintext, capture_output=True, check=False,
    )
    if result.returncode != 0:
        sys.exit(f"openssl failed: {result.stderr.decode(errors='replace')}")
    dst.write_bytes(header + result.stdout)


def main() -> None:
    p = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    p.add_argument("input", type=pathlib.Path, help="plaintext firmware (as emitted by sfm_decrypt.py)")
    p.add_argument("output", type=pathlib.Path, help="where to write the .sfm")
    p.add_argument("--header", type=pathlib.Path, default=None,
                   help="16-byte header file (default: value captured from the sample firmware)")
    args = p.parse_args()
    header = DEFAULT_HEADER if args.header is None else args.header.read_bytes()
    encrypt(args.input, args.output, header)


if __name__ == "__main__":
    main()
