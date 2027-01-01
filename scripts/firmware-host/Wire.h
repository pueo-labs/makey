// The ESP32 Wire class as the libraries see it: a failed read gives 0 bytes, and
// endTransmission(false) always says 0 because nothing is sent until the read.
#pragma once
#include "Arduino.h"
#define I2C_BUFFER_LENGTH 128

// A made-up part. power_on() is called when it is plugged in.
struct Chip {
  uint8_t address;
  bool plugged = true;
  explicit Chip(uint8_t a);
  virtual void power_on() = 0;
  virtual bool write(const uint8_t *data, size_t n) = 0;  // false: not acknowledged
  virtual bool read(uint8_t *data, size_t n) = 0;
  void plug(bool in) {
    if (in && !plugged) power_on();
    plugged = in;
  }
};

class TwoWire : public Stream {
 public:
  TwoWire(uint8_t) {}
  virtual bool begin() final { return true; }
  virtual bool setClock(uint32_t hz) { clock = hz; return true; }
  void setTimeOut(uint16_t ms) { timeout = ms; }
  virtual void beginTransmission(uint8_t a) { to = a; tx.clear(); }
  virtual uint8_t endTransmission(bool stop);
  virtual uint8_t endTransmission() { return endTransmission(true); }
  virtual size_t requestFrom(uint8_t a, size_t n, bool stop);
  virtual size_t requestFrom(uint8_t a, size_t n) { return requestFrom(a, n, true); }
  size_t write(uint8_t c) override { return write(&c, 1); }
  size_t write(const uint8_t *d, size_t n) override { tx.append((const char *)d, n); return n; }
  int available() override { return rx.size(); }
  int read() override {
    if (rx.empty()) return -1;
    int c = (uint8_t)rx[0];
    rx.erase(0, 1);
    return c;
  }

  bool blocked = false;    // SDA held low: every call runs into the time limit
  long calls = 0;          // transfers so far
  long cut_at = -1;        // pulls the cable of `cut` at this transfer
  Chip *cut = nullptr;
 private:
  uint32_t clock = 100000, timeout = 50;
  uint8_t to = 0;
  bool held = false;       // a write waits for the read that follows it
  std::string tx, rx;
  Chip *reach(uint8_t a, size_t bytes);
};
extern TwoWire Wire;
