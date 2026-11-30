"""Record the sniffer's edge stream to a file.  Usage: python capture.py COM5 60 out.txt
(needs pyserial: pip install pyserial). Run the stock program's Read etc. while this records."""
import sys
import time

import serial

port, seconds, out = sys.argv[1], float(sys.argv[2]), sys.argv[3]
with serial.Serial(port, 2000000, timeout=0.2) as s, open(out, "w") as f:
    end = time.time() + seconds
    while time.time() < end:
        line = s.readline().decode(errors="replace")
        if line:
            f.write(line if line.endswith("\n") else line + "\n")
print("saved", out)
