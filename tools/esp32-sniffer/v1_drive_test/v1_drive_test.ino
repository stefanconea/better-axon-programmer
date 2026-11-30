// Does a v1 (Axon) servo accept a 3.3 V logic high from an ESP32? This sketch ONLY sends READ requests (identity 8A, read CD):
// it never writes settings and never enters the bootloader. Wiring (the stock programmer's signal wire must be disconnected from the servo):
//   servo signal --[1 kOhm]-- TX_PIN (GPIO5)         the 1k limits the current in both directions, whoever wins the line
//   servo signal --[10k]--+--[20k]-- GND ; the middle point -> RX_PIN (GPIO4)      (same divider as the sniffer, 5 V -> 3.3 V)
//   servo GND -> ESP GND ; servo V+ from its own supply (not from the ESP). Power the servo AFTER the sketch is running.
// The pin is released (high impedance) whenever it is not sending, so the servo can answer. Frames are bit-banged at 9600 baud 8N1
// (and received the same way: the ESP's hardware UART drops the 0x00 bytes of the reply). USB serial commands (2 Mbaud ignored, CDC):
//   test            3 lows x 3 tries: identity request after a low of 0 / 100 / 286 ms; prints how many got a valid reply
//   id [lowms]      one identity request, optionally preceded by a low pulse, prints the reply bytes
//   read [lowms]    one read request (59 bytes at offset 0), prints the reply length and checksum result
//   echo            send the identity request and read it back on RX (checks our own frame, no servo reply needed)
//   baud N          bit-bang speed (default 9600)
#include <Arduino.h>

#ifndef TX_PIN
#define TX_PIN 5
#endif
#ifndef RX_PIN
#define RX_PIN 4
#endif

static uint32_t bitUs = 104;   // 1e6 / 9600
static bool holdHigh = false;  // after the request: keep driving high through the 1k (true) or release the pin (false)

static void waitUntil(uint32_t t) { while ((int32_t)(micros() - t) < 0) {} }

static uint32_t baudRate = 9600;
static inline uint32_t bt(int k) { return (uint32_t)((uint64_t)k * 1000000ULL / baudRate); }   // time of bit boundary k, in us

static void sendByte(uint8_t b, uint32_t &t) {   // t = time of this byte's start bit
  uint32_t t0 = t;
  digitalWrite(TX_PIN, LOW); waitUntil(t0 + bt(1));
  for (int i = 0; i < 8; i++) { digitalWrite(TX_PIN, (b >> i) & 1); waitUntil(t0 + bt(i + 2)); }
  digitalWrite(TX_PIN, HIGH); waitUntil(t0 + bt(10));
  t = t0 + bt(10);
}

static int receive(uint8_t *buf, int max, uint32_t firstTimeoutUs) {
  int n = 0;
  { uint32_t w = micros(); while (!digitalRead(RX_PIN)) { if (micros() - w > firstTimeoutUs) return -1; } }   // idle low after we released it: wait for the servo to bring the line up
  while (n < max) {
    uint32_t limit = n ? 2500 : firstTimeoutUs;       // gap that ends the reply
    uint32_t w = micros();
    while (digitalRead(RX_PIN)) { if (micros() - w > limit) return n; }
    uint32_t s0 = micros();                             // falling edge = start bit
    uint8_t b = 0;
    for (int i = 0; i < 8; i++) { waitUntil(s0 + (bt(i + 1) + bt(i + 2)) / 2); b |= digitalRead(RX_PIN) << i; }
    waitUntil(s0 + (bt(9) + bt(10)) / 2);                         // middle of the stop bit
    buf[n++] = b;
    while (!digitalRead(RX_PIN)) { if (micros() - s0 > bt(12)) break; }
  }
  return n;
}

static int exchange(const uint8_t *req, int len, uint32_t lowMs, uint8_t *rep, int max) {
  noInterrupts();
  pinMode(TX_PIN, OUTPUT);
  if (lowMs) { digitalWrite(TX_PIN, LOW); interrupts(); delay(lowMs); noInterrupts(); digitalWrite(TX_PIN, HIGH); delayMicroseconds(20000); }
  digitalWrite(TX_PIN, HIGH);
  uint32_t t = micros() + 200;
  waitUntil(t);
  for (int i = 0; i < len; i++) sendByte(req[i], t);
  delayMicroseconds(100);
  if (!holdHigh) pinMode(TX_PIN, INPUT);                 // release the line so the servo can answer (or keep it weakly high)
  int n = receive(rep, max, 30000);
  interrupts();
  pinMode(TX_PIN, INPUT);
  return n;
}

static bool checksumOk(const uint8_t *f, int n) {
  if (n < 5 || f[0] != 0xFF || f[1] != 0xFF || n != 4 + f[3]) return false;
  uint8_t s = f[2] + f[3];
  for (int i = 4; i < n - 1; i++) s += f[i];
  return (uint8_t)~s == f[n - 1];
}

static void show(const char *what, const uint8_t *r, int n) {
  if (n < 0) { Serial.printf("%s: line stuck LOW after the request (no pull-up, nobody drives it high)\n", what); return; }
  Serial.printf("%s: %d bytes", what, n);
  for (int i = 0; i < n && i < 24; i++) Serial.printf(" %02X", r[i]);
  if (n > 24) Serial.print(" ...");
  Serial.printf("  -> %s\n", n == 0 ? "NO REPLY" : checksumOk(r, n) ? "valid frame" : "garbage / bad checksum");
}

static const uint8_t ID_REQ[] = {0xFF, 0xFF, 0x01, 0x04, 0x8A, 0x00, 0x04, 0x6C};
static const uint8_t READ_REQ[] = {0xFF, 0xFF, 0x01, 0x04, 0xCD, 0x00, 0x3B, 0xF2};

// Sends the identity request and reads our own bits back on RX in the middle of every bit: proves the frame on the wire is right.
static void echoTest() {
  uint8_t got[sizeof ID_REQ];
  noInterrupts();
  pinMode(TX_PIN, OUTPUT); digitalWrite(TX_PIN, HIGH);
  uint32_t t = micros() + 300; waitUntil(t);
  for (size_t k = 0; k < sizeof ID_REQ; k++) {
    uint8_t b = ID_REQ[k], r = 0; uint32_t t0 = t;
    digitalWrite(TX_PIN, LOW); waitUntil(t0 + bt(1));
    for (int i = 0; i < 8; i++) { digitalWrite(TX_PIN, (b >> i) & 1); waitUntil(t0 + (bt(i + 1) + bt(i + 2)) / 2); r |= digitalRead(RX_PIN) << i; waitUntil(t0 + bt(i + 2)); }
    digitalWrite(TX_PIN, HIGH); waitUntil(t0 + bt(10)); t = t0 + bt(10);
    got[k] = r;
  }
  pinMode(TX_PIN, INPUT);
  interrupts();
  Serial.print("# sent: "); for (size_t k = 0; k < sizeof ID_REQ; k++) Serial.printf("%02X ", ID_REQ[k]);
  Serial.print("\n# echo: "); bool ok = true;
  for (size_t k = 0; k < sizeof ID_REQ; k++) { Serial.printf("%02X ", got[k]); ok &= got[k] == ID_REQ[k]; }
  Serial.printf("\n# echo test: %s\n", ok ? "OK, our frame is correct on the wire" : "MISMATCH, the transmit path or timing is wrong");
}

// Runs the stock programmer's 333 Hz servo pulse train (1500 us high every 3 ms) for `sec` seconds and, once a second, sends the identity
// request in the gap after a pulse (variant A: right after the high part, variant B: after the low part plus an idle-high gap).
// Power the servo while this runs: the servo then starts with a valid pulse train on its signal wire, like with the real programmer.
static void pulseTest(int sec) {
  uint8_t rep[96]; int cnt = 0, attempt = 0, okA = 0, okB = 0;
  uint32_t end = millis() + (uint32_t)sec * 1000;
  Serial.printf("# pulse train for %d s, a request every second (A = right after a high pulse, B = after the low part)\n", sec);
  while ((int32_t)(millis() - end) < 0) {
    pinMode(TX_PIN, OUTPUT);
    digitalWrite(TX_PIN, HIGH); delayMicroseconds(1500);
    if (++cnt % 333 == 0) {
      bool b = (attempt++ & 1) != 0;
      if (b) { digitalWrite(TX_PIN, LOW); delayMicroseconds(1500); digitalWrite(TX_PIN, HIGH); delayMicroseconds(2000); }
      int n = exchange(ID_REQ, sizeof ID_REQ, 0, rep, sizeof rep);
      bool good = n > 0 && checksumOk(rep, n);
      if (good) { if (b) okB++; else okA++; }
      Serial.printf("  attempt %d (%s): ", attempt, b ? "B" : "A"); show("identity", rep, n);
    } else {
      digitalWrite(TX_PIN, LOW); delayMicroseconds(1500);
    }
  }
  pinMode(TX_PIN, INPUT);
  Serial.printf("# PULSE TOTAL A %d, B %d valid replies out of %d attempts\n", okA, okB, attempt);
}

static void handle(char *line) {
  uint8_t rep[96]; int n; unsigned long v;
  if (!strncmp(line, "pulse", 5)) { int sec = 20; sscanf(line, "pulse %d", &sec); pulseTest(sec); }
  else if (!strncmp(line, "echo", 4)) echoTest();
  else if (!strncmp(line, "levels", 6)) {
    pinMode(TX_PIN, OUTPUT); digitalWrite(TX_PIN, HIGH); delay(20); int a = digitalRead(RX_PIN);
    digitalWrite(TX_PIN, LOW); delay(20); int b = digitalRead(RX_PIN);
    pinMode(TX_PIN, INPUT); delay(20); int c = digitalRead(RX_PIN);
    pinMode(TX_PIN, OUTPUT); digitalWrite(TX_PIN, HIGH); delay(20); int mvH = analogReadMilliVolts(RX_PIN);
    digitalWrite(TX_PIN, LOW); delay(20); int mvL = analogReadMilliVolts(RX_PIN);
    pinMode(TX_PIN, INPUT); delay(20); int mvR = analogReadMilliVolts(RX_PIN);
    Serial.printf("# GPIO4 millivolts (line = x1.5 through the 10k/20k divider): TX high %d -> line ~%d mV, TX low %d, released %d -> line ~%d mV\n", mvH, mvH * 3 / 2, mvL, mvR, mvR * 3 / 2);
    Serial.printf("# RX sees: TX driven high=%d, TX driven low=%d, TX released=%d  (released=0 means nothing pulls the line up)\n", a, b, c);
  } else if (!strncmp(line, "mode hold", 9)) { holdHigh = true; Serial.println("# after the request the pin keeps driving high (1k)"); }
  else if (!strncmp(line, "mode release", 12)) { holdHigh = false; Serial.println("# after the request the pin is released"); }
  else if (sscanf(line, "baud %lu", &v) == 1 && v >= 300 && v <= 115200) { baudRate = v; bitUs = 1000000UL / v; Serial.printf("# baud %lu\n", v); }
  else if (!strncmp(line, "test", 4)) {
    const uint32_t lows[3] = {0, 100, 286}; int ok = 0;
    for (int k = 0; k < 3; k++) {
      int okk = 0;
      for (int i = 0; i < 3; i++) {
        n = exchange(ID_REQ, sizeof ID_REQ, lows[k], rep, sizeof rep);
        bool good = n > 0 && checksumOk(rep, n); okk += good; ok += good;
        Serial.printf("  low %3u ms try %d: ", (unsigned)lows[k], i + 1); show("identity", rep, n); delay(400);
      }
      Serial.printf("# low %u ms: %d/3 valid replies\n", (unsigned)lows[k], okk);
    }
    Serial.printf("# TOTAL %d/9 valid replies -> %s\n", ok, ok ? "the servo accepts our 3.3 V high" : "no reply: 3.3 V high not accepted, or wiring/timing problem");
  } else if (!strncmp(line, "id", 2)) {
    unsigned long low = 0; sscanf(line, "id %lu", &low);
    n = exchange(ID_REQ, sizeof ID_REQ, low, rep, sizeof rep); show("identity", rep, n);
  } else if (!strncmp(line, "read", 4)) {
    unsigned long low = 0; sscanf(line, "read %lu", &low);
    n = exchange(READ_REQ, sizeof READ_REQ, low, rep, sizeof rep); show("read 59 bytes", rep, n);
  }
}

void setup() {
  Serial.begin(115200);
  pinMode(TX_PIN, INPUT);            // released: nothing is driven until a command arrives
  pinMode(RX_PIN, INPUT);
  setCpuFrequencyMhz(240);
  delay(500);
  Serial.printf("# v1 drive test: TX=GPIO%d (1k to the line), RX=GPIO%d (10k/20k divider). Commands: test | id [lowms] | read [lowms] | baud N\n", TX_PIN, RX_PIN);
}

void loop() {
  static char line[40]; static size_t n = 0;
  while (Serial.available()) {
    char c = (char)Serial.read();
    if (c == '\n' || c == '\r') { line[n] = 0; if (n) handle(line); n = 0; }
    else if (n < sizeof line - 1) line[n++] = c;
  }
}
