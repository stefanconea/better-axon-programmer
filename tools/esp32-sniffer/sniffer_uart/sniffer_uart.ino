// Passive UART sniffer for the single wire between the Axon programmer and the servo (ESP32-S2 / S3, Arduino-ESP32 3.x).
// The wire is serial, 8N1, idle high, 3.3 V: 57600 baud for the application, 115200 baud during a firmware update (see
// ../README.md). The board's two hardware UARTs both receive the same pin (GPIO matrix fan-out), one at each speed, so there is
// no timing jitter and no need to know in advance which speed is in use. Receive only: no TX pin is used, nothing is sent.
//
// Bytes are grouped into frames by the gap between them (a gap over 1 ms starts a new frame) and each frame is sent over USB as
//   F <baud> <ms since start> <length> <hex bytes>
// A UART at the wrong speed only produces garbage; the PC side keeps the speed whose frames have a valid structure. The 333 Hz
// servo pulse train shows up as stray 0x00 bytes (breaks); frames made only of 0x00 are dropped and only counted.
// Lines starting with "#" are status. The status line also reports `minpulse` (the shortest pulse seen in the last 2 s, between 2.5
// and 400 us, measured by a light edge interrupt on the same pin): that is about one bit time, so 1e6 / minpulse is roughly the baud
// rate of whatever is on the wire. To change the two receivers' speeds without re-uploading, send a line over USB serial:
//   baud <rate A> <rate B>        (for example "baud 9600 38400")
// Edge log mode: "edges 1" also prints every edge as "E <cycle count at 240 MHz> <level after the edge>" ("edges 0" stops it). At slow
// baud rates the edge timing (a microsecond or two of jitter) is exact enough to decode bytes offline, and it cannot drop the long
// low pulse of a 0x00 byte the way a hardware UART can.
#include <Arduino.h>
#include "driver/gpio.h"

#ifndef RX_PIN
#define RX_PIN 4              // GPIO4, change if your board differs
#endif
#define GAP_US 1000           // a pause longer than this ends a frame
#define MAX_FRAME 1024

struct Rx {
  HardwareSerial *port;
  uint32_t baud;
  uint8_t frame[MAX_FRAME];
  size_t len;
  uint32_t tFirst, tLast;
  uint32_t frames, junk, dropped;
};

static Rx rx[2] = {{&Serial1, 57600}, {&Serial0, 115200}};

// shortest-pulse tracker (cycle counts at 240 MHz): pulses under 2.5 us are noise, over 400 us are not bit times
static volatile uint32_t lastEdge = 0, minPulse = 0xFFFFFFFFu;
#define EDGE_RING 8192        // power of two; one edge = the cycle counter with its lowest bit replaced by the level
static uint32_t edgeRing[EDGE_RING];
static volatile uint32_t edgeHead = 0, edgeOverflow = 0;
static uint32_t edgeTail = 0;
static volatile bool edgeMode = false;
static void IRAM_ATTR onEdge() {
  uint32_t c = ESP.getCycleCount();
  uint32_t w = c - lastEdge;
  lastEdge = c;
  if (w > 600 && w < 96000 && w < minPulse) minPulse = w;
  if (edgeMode) {
    uint32_t h = edgeHead;
    if (((h + 1) & (EDGE_RING - 1)) == edgeTail) { edgeOverflow++; return; }
    edgeRing[h] = (c & ~1u) | (uint32_t)gpio_get_level((gpio_num_t)RX_PIN);
    edgeHead = (h + 1) & (EDGE_RING - 1);
  }
}

static void applyBauds(uint32_t a, uint32_t b) {
  rx[0].baud = a;
  rx[1].baud = b;
  for (auto &r : rx) {
    r.port->end();
    r.port->setRxBufferSize(8192);
    r.port->begin(r.baud, SERIAL_8N1, RX_PIN, -1);
    r.len = 0;
  }
  Serial.printf("# bauds now %lu,%lu\n", (unsigned long)a, (unsigned long)b);
}

static void commands() {
  static char line[40];
  static size_t n = 0;
  while (Serial.available()) {
    char ch = (char)Serial.read();
    if (ch == '\n' || ch == '\r') {
      line[n] = 0;
      unsigned long a, b;
      int e;
      if (n && sscanf(line, "edges %d", &e) == 1) {
        edgeTail = edgeHead;
        edgeMode = (e != 0);
        Serial.printf("# edges %s\n", edgeMode ? "on" : "off");
      } else if (n && sscanf(line, "baud %lu %lu", &a, &b) == 2 && a >= 300 && a <= 3000000 && b >= 300 && b <= 3000000) applyBauds(a, b);
      n = 0;
    } else if (n < sizeof(line) - 1) {
      line[n++] = ch;
    }
  }
}
static void flushFrame(Rx &r) {
  if (r.len == 0) return;
  bool allZero = true;
  for (size_t i = 0; i < r.len; i++) {
    if (r.frame[i] != 0) { allZero = false; break; }
  }
  if (allZero) {
    r.junk++;
  } else {
    r.frames++;
    Serial.printf("F %lu %lu %u ", (unsigned long)r.baud, (unsigned long)(r.tFirst / 1000), (unsigned)r.len);
    for (size_t i = 0; i < r.len; i++) Serial.printf("%02x", r.frame[i]);
    Serial.print("\n");
  }
  r.len = 0;
}

static void pump(Rx &r) {
  while (r.port->available()) {
    int b = r.port->read();
    uint32_t now = micros();
    if (r.len && (uint32_t)(now - r.tLast) > GAP_US) flushFrame(r);
    if (r.len == 0) r.tFirst = now;
    r.frame[r.len++] = (uint8_t)b;
    if (r.len >= MAX_FRAME) flushFrame(r);   // a continuous stream is cut into 1024-byte lines, nothing is dropped
    r.tLast = now;
  }
  if (r.len && (uint32_t)(micros() - r.tLast) > GAP_US) flushFrame(r);
}

void setup() {
  Serial.begin(2000000);                       // native USB CDC ignores the rate
  setCpuFrequencyMhz(240);
  delay(500);
  for (auto &r : rx) {
    r.port->setRxBufferSize(8192);
    r.port->begin(r.baud, SERIAL_8N1, RX_PIN, -1);   // receive only
  }
  pinMode(RX_PIN, INPUT);
  attachInterrupt(digitalPinToInterrupt(RX_PIN), onEdge, CHANGE);
  Serial.printf("# uart sniffer start rx_pin=%d bauds=%lu,%lu\n", RX_PIN, (unsigned long)rx[0].baud, (unsigned long)rx[1].baud);
}

void loop() {
  static uint32_t lastReport = 0;
  commands();
  pump(rx[0]);
  pump(rx[1]);
  while (edgeTail != edgeHead) {
    uint32_t v = edgeRing[edgeTail];
    Serial.printf("E %u %u\n", v & ~1u, v & 1u);
    edgeTail = (edgeTail + 1) & (EDGE_RING - 1);
  }
  if (millis() - lastReport > 2000) {
    lastReport = millis();
    uint32_t mp = minPulse;
    minPulse = 0xFFFFFFFFu;
    char mpText[40];
    if (mp == 0xFFFFFFFFu) snprintf(mpText, sizeof(mpText), "none");
    else snprintf(mpText, sizeof(mpText), "%.1fus(~%lu baud)", mp / 240.0, (unsigned long)(240000000.0 / mp));
    Serial.printf("# alive %lu frames=%lu junk=%lu dropped=%lu | %lu frames=%lu junk=%lu dropped=%lu | minpulse=%s edge_overflow=%lu\n",
                  (unsigned long)rx[0].baud, (unsigned long)rx[0].frames, (unsigned long)rx[0].junk, (unsigned long)rx[0].dropped,
                  (unsigned long)rx[1].baud, (unsigned long)rx[1].frames, (unsigned long)rx[1].junk, (unsigned long)rx[1].dropped, mpText, (unsigned long)edgeOverflow);
  }
}
