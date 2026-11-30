// Passive single-wire sniffer for the Axon servo signal line (ESP32-S2 or S3, Arduino-ESP32 3.x).
// It only LISTENS: the pin is an input, nothing is ever driven.
// Every edge on SIGNAL_PIN is timestamped with the CPU cycle counter (240 MHz, ~4 ns) and sent over USB as
//   "E <cycle_count> <level_after_edge>"
// Lines starting with "#" are status. Decode on the PC with analyze.py.
#include <Arduino.h>
#include "driver/gpio.h"

#ifndef SIGNAL_PIN
#define SIGNAL_PIN 4          // GPIO4, change if your board differs
#endif
#define RING 8192             // edges buffered between USB writes (power of two); 4 bytes each so it fits the S2's RAM

// One edge = the cycle counter with its lowest bit replaced by the level after the edge (4 ns resolution is plenty).
static uint32_t ring[RING];
static volatile uint32_t head = 0;      // written by the ISR
static uint32_t tail = 0;               // read by loop()
static volatile uint32_t overflow = 0;

static void IRAM_ATTR onEdge() {
  uint32_t c = ESP.getCycleCount();
  uint32_t h = head;
  if (((h + 1) & (RING - 1)) == tail) { overflow++; return; }
  ring[h] = (c & ~1u) | (uint32_t)gpio_get_level((gpio_num_t)SIGNAL_PIN);
  head = (h + 1) & (RING - 1);
}

void setup() {
  Serial.begin(2000000);                 // native USB CDC ignores the rate
  setCpuFrequencyMhz(240);
  pinMode(SIGNAL_PIN, INPUT);            // no pull: do not load the line
  delay(500);
  Serial.printf("# sniffer start pin=%d cpu_mhz=%u idle_level=%d\n", SIGNAL_PIN, getCpuFrequencyMhz(), digitalRead(SIGNAL_PIN));
  attachInterrupt(digitalPinToInterrupt(SIGNAL_PIN), onEdge, CHANGE);
}

void loop() {
  static uint32_t lastReport = 0;
  while (tail != head) {
    Serial.printf("E %u %u\n", ring[tail] & ~1u, ring[tail] & 1u);
    tail = (tail + 1) & (RING - 1);
  }
  if (millis() - lastReport > 2000) {
    lastReport = millis();
    Serial.printf("# alive overflow=%u level=%d\n", overflow, digitalRead(SIGNAL_PIN));
  }
}
