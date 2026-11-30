"""Record UART frames only (no edge log): python capture_uart.py COM11 seconds out.txt"""
import sys, time, serial
port, seconds, out = sys.argv[1], float(sys.argv[2]), sys.argv[3]
with serial.Serial(port, 2000000, timeout=0.2) as s, open(out, "w") as f:
    s.write(b"edges 0\n"); time.sleep(0.2)
    s.write(b"baud 9600 115200\n"); time.sleep(0.8); s.reset_input_buffer()
    end = time.time() + seconds
    while time.time() < end:
        line = s.readline().decode(errors="replace")
        if line:
            f.write(line if line.endswith("\n") else line + "\n"); f.flush()
print("saved", out)
