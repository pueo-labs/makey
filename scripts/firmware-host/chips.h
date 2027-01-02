// Made-up parts that answer like the real ones, down to what they forget when they
// lose power. Registers are from the datasheets, as used by the libraries.
#pragma once
#include <array>
#include <functional>
#include <map>
#include <vector>
#include "Wire.h"

inline std::vector<Chip *> chips;
inline Chip::Chip(uint8_t a) : address(a) { chips.push_back(this); }

// 8-bit registers that count up while reading or writing.
struct RegisterChip : Chip {
  using Chip::Chip;
  uint8_t reg[256] = {}, at = 0;
  virtual void wrote(uint8_t r, uint8_t v) { reg[r] = v; }
  virtual uint8_t value(uint8_t r) { return reg[r]; }
  virtual uint8_t index(uint8_t r) { return r; }
  void power_on() override { memset(reg, 0, sizeof reg); }
  bool write(const uint8_t *d, size_t n) override {
    if (n) at = index(d[0]);
    for (size_t i = 1; i < n; i++) wrote(at++, d[i]);
    return true;
  }
  bool read(uint8_t *d, size_t n) override {
    while (n--) *d++ = value(at++);
    return true;
  }
};

struct Veml7700 : Chip {
  uint16_t reg[8];
  uint8_t at = 0;
  float lux = 120;
  Veml7700() : Chip(0x10) { power_on(); }
  void power_on() override { memset(reg, 0, sizeof reg); reg[0] = 1; }  // starts switched off
  bool write(const uint8_t *d, size_t n) override {
    if (n) at = d[0] & 7;
    if (n == 3) reg[at] = d[1] | d[2] << 8;
    return true;
  }
  bool read(uint8_t *d, size_t n) override {
    static const float gain[] = {1, 2, 0.125f, 0.25f};
    uint16_t v = reg[at];
    if (at == 4) v = reg[0] & 1 ? 0 : lux / (0.0036f * 8 * 2 / gain[reg[0] >> 11 & 3]);
    d[0] = v;
    if (n > 1) d[1] = v >> 8;
    return true;
  }
};

inline uint8_t crc8(const uint8_t *d) {
  uint8_t c = 0xFF;
  for (int i = 0; i < 2; i++) {
    c ^= d[i];
    for (int b = 0; b < 8; b++) c = c & 0x80 ? c << 1 ^ 0x31 : c << 1;
  }
  return c;
}
inline void put_word(uint8_t *d, uint16_t v) { d[0] = v >> 8; d[1] = v; d[2] = crc8(d); }

struct Sht4x : Chip {
  uint32_t asked = 0;
  bool busy = false;
  float temperature = 21.5f, humidity = 40;
  Sht4x() : Chip(0x44) {}
  void power_on() override { busy = false; }
  bool write(const uint8_t *d, size_t n) override {
    if (n && d[0] == 0xFD) { busy = true; asked = millis(); }
    return true;
  }
  bool read(uint8_t *d, size_t n) override {
    if (!busy || millis() - asked < 9 || n != 6) return false;
    put_word(d, (temperature + 45) * 65535 / 175);
    put_word(d + 3, (humidity + 6) * 65535 / 125);
    busy = false;
    return true;
  }
};

struct Scd4x : Chip {
  enum { IDLE, STOPPING, MEASURING } state = IDLE;
  uint32_t since = 0;
  uint16_t co2 = 812, command = 0;
  bool dead = false;  // answers, but never has a reading
  Scd4x() : Chip(0x62) {}
  void power_on() override { state = IDLE; }
  bool ready() { return state == MEASURING && !dead && millis() - since >= 5000; }
  bool write(const uint8_t *d, size_t n) override {
    if (n < 2) return n == 0;
    if (state == STOPPING && millis() - since >= 500) state = IDLE;
    command = d[0] << 8 | d[1];
    if (command == 0x3F86) { state = STOPPING; since = millis(); return true; }
    if (command == 0x21B1) {
      if (state != IDLE) return false;
      state = MEASURING;
      since = millis();
      return true;
    }
    return state == MEASURING && (command == 0xE4B8 || (command == 0xEC05 && ready()));
  }
  bool read(uint8_t *d, size_t n) override {
    if (command == 0xE4B8 && n == 3) { put_word(d, ready() ? 0x8006 : 0x8000); return true; }
    if (command != 0xEC05 || n != 9) return false;
    put_word(d, co2);
    put_word(d + 3, 65535 / 175 * (22 + 45));
    put_word(d + 6, 32768);
    since = millis();
    return true;
  }
};

struct Ltr390 : RegisterChip {
  uint32_t since = 0, uv = 345;
  Ltr390() : RegisterChip(0x53) { power_on(); }
  void power_on() override { RegisterChip::power_on(); reg[0x06] = 0xB2; }
  bool write(const uint8_t *d, size_t n) override {
    if (n == 2 && d[0] == 0 && d[1] & 0x10) { power_on(); return false; }  // resets without answering
    return RegisterChip::write(d, n);
  }
  uint8_t value(uint8_t r) override {
    bool on = reg[0] & 2;
    if (r == 0x07) {
      bool fresh = on && millis() - since >= 100;
      if (fresh) since = millis();
      return fresh ? 8 : 0;
    }
    if (r >= 0x10 && r <= 0x12) return reg[0] & 8 ? uv >> (8 * (r - 0x10)) : 0;
    return reg[r];
  }
};

struct Lis3dh : RegisterChip {
  Lis3dh() : RegisterChip(0x18) { power_on(); }
  void power_on() override { RegisterChip::power_on(); reg[0x0F] = 0x33; reg[0x20] = 7; }
  uint8_t index(uint8_t r) override { return r & 0x7F; }
  uint8_t value(uint8_t r) override {
    if (r == 0x2C || r == 0x2D) return !(reg[0x20] >> 4) ? 0 : r == 0x2C ? 0x80 : 0x3E;  // 1 g on z
    return reg[r];
  }
};

struct Lsm6dsox : RegisterChip {
  Lsm6dsox() : RegisterChip(0x6A) { power_on(); }
  void power_on() override { RegisterChip::power_on(); reg[0x0F] = 0x6C; }
  void wrote(uint8_t r, uint8_t v) override {
    if (r == 0x12 && v & 1) power_on();
    else reg[r] = v;
  }
  uint8_t value(uint8_t r) override {
    if (r == 0x2D) return reg[0x10] >> 4 ? 0x20 : 0;  // 1 g on z at 4 g full scale
    return reg[r];
  }
};

struct Drv2605 : RegisterChip {
  int plays = 0;
  Drv2605() : RegisterChip(0x5A) { power_on(); }
  void power_on() override { RegisterChip::power_on(); reg[0x01] = 0x40; reg[0x03] = 1; }  // asleep
  void wrote(uint8_t r, uint8_t v) override {
    reg[r] = v;
    if (r == 0x0C && v) plays += reg[0x01] == 0;
  }
};

struct Ds3231 : RegisterChip {
  bool coin_cell = true;
  uint64_t base_us = 0;
  int seconds = 0;  // since midnight on the day in reg[4..6]
  Ds3231() : RegisterChip(0x68) { lose_time(); }
  void lose_time() {
    memset(reg, 0, sizeof reg);
    reg[4] = reg[5] = 1;
    reg[0x0F] = 0x80;
    seconds = 0;
    base_us = now_us;
  }
  void power_on() override { if (!coin_cell) lose_time(); }
  static uint8_t bcd(int v) { return v / 10 << 4 | v % 10; }
  static int dec(uint8_t v) { return (v >> 4) * 10 + (v & 15); }
  uint8_t value(uint8_t r) override {
    int s = seconds + (now_us - base_us) / 1000000;
    if (r == 0) return bcd(s % 60);
    if (r == 1) return bcd(s / 60 % 60);
    if (r == 2) return bcd(s / 3600 % 24);
    return reg[r];
  }
  bool write(const uint8_t *d, size_t n) override {
    if (n >= 4 && d[0] == 0) {
      seconds = dec(d[1]) + 60 * dec(d[2]) + 3600 * dec(d[3]);
      base_us = now_us;
    }
    return RegisterChip::write(d, n);
  }
};

// The encoder board. Its counter starts again from 0 when it resets.
struct Seesaw : Chip {
  int32_t count = 0;
  bool down = false, pull_up = false;
  uint16_t at = 0;
  uint32_t reset_ms = 0;
  int garbage = 0;  // this many position reads give nonsense
  Seesaw() : Chip(0x36) { power_on(); }
  void power_on() override { count = 0; pull_up = false; reset_ms = millis() - 100; }
  bool awake() { return millis() - reset_ms >= 5; }
  bool write(const uint8_t *d, size_t n) override {
    if (!awake()) return false;
    if (n >= 2) at = d[0] << 8 | d[1];
    if (n == 3 && at == 0x007F) { power_on(); reset_ms = millis(); }
    if (n == 6 && at == 0x010B) pull_up = true;
    if (n == 6 && at == 0x1130) count = (int32_t)((uint32_t)d[2] << 24 | d[3] << 16 | d[4] << 8 | d[5]);
    return true;
  }
  bool read(uint8_t *d, size_t n) override {
    if (!awake()) return false;
    uint32_t v = 0;
    if (at == 0x0001) v = 0x87u << 24;
    if (at == 0x1130) v = garbage-- > 0 ? 0x5A5A1234 : count;
    if (at == 0x0104) v = pull_up && !down ? 1u << 24 : 0;
    if (garbage < 0) garbage = 0;
    for (size_t i = 0; i < n; i++) d[i] = i < 4 ? v >> (24 - 8 * i) : 0;
    return true;
  }
};

struct Vl53l1x : Chip {
  uint8_t reg[0x300];
  uint16_t at = 0, mm = 733;
  uint32_t since = 0;
  bool dead = false;
  Vl53l1x() : Chip(0x29) { power_on(); }
  void power_on() override {
    memset(reg, 0, sizeof reg);
    reg[0x10F] = 0xEA; reg[0x110] = 0xCC;
    reg[0xE5] = 3;
  }
  bool write(const uint8_t *d, size_t n) override {
    if (n < 2) return true;
    at = (d[0] << 8 | d[1]) % sizeof reg;
    for (size_t i = 2; i < n; i++) {
      if (at == 0x87 && d[i] == 0x40) since = millis();
      if (at == 0x86) since = millis();
      reg[at++] = d[i];
    }
    return true;
  }
  bool read(uint8_t *d, size_t n) override {
    for (; n--; at++) {
      uint8_t v = reg[at % sizeof reg];
      bool ready = reg[0x87] == 0x40 && !dead && millis() - since >= 100;
      bool high_when_ready = !(reg[0x30] >> 4 & 1);
      if (at == 0x31) v = ready == high_when_ready;
      if (at == 0x89) v = 9;
      if (at == 0x96) v = mm >> 8;
      if (at == 0x97) v = mm;
      *d++ = v;
    }
    return true;
  }
};

// Picture memory and a display that is off and full of noise at power-on.
struct Ssd1306 : Chip {
  uint8_t ram[1024];
  size_t at = 0;
  bool on = false;
  explicit Ssd1306(uint8_t a) : Chip(a) { power_on(); }
  void power_on() override { on = false; memset(ram, 0xA5, sizeof ram); }
  bool write(const uint8_t *d, size_t n) override {
    if (!n) return true;
    for (size_t i = 1; i < n; i++) {
      if (d[0] == 0x40) ram[at++ % sizeof ram] = d[i];
      else if (d[i] == 0xAF) on = true;
      else if (d[i] == 0x22) at = 0;
    }
    return true;
  }
  bool read(uint8_t *, size_t) override { return false; }
};

// Something in front of the gesture sensor: up, down, left and right brightness at
// a moment in ms.
typedef std::array<uint8_t, 4> Light;
struct Apds9960 : RegisterChip {
  std::function<Light(uint32_t)> scene = [](uint32_t) { return Light{}; };
  std::vector<Light> fifo;
  bool engaged = false;
  uint64_t next_us = 0;
  size_t fifo_reads = 0;
  int part = 0;
  Apds9960() : RegisterChip(0x39) { power_on(); }
  void power_on() override {
    RegisterChip::power_on();
    reg[0x92] = 0xAB;
    fifo.clear();
    engaged = false;
    next_us = now_us;
  }
  void run() {
    for (; next_us <= now_us; next_us += 4200) {
      if (!(reg[0x80] & 0x40)) continue;
      Light l = scene(next_us / 1000);
      if (!engaged) engaged = (l[0] + l[1] + l[2] + l[3]) / 4 > reg[0xA0];
      else if (!(reg[0xAB] & 1)) engaged = *std::max_element(l.begin(), l.end()) >= reg[0xA1];
      if ((engaged || reg[0xAB] & 1) && fifo.size() < 32) fifo.push_back(l);
    }
  }
  void wrote(uint8_t r, uint8_t v) override {
    run();
    reg[r] = v;
    if (r == 0xAB && v & 4) { fifo.clear(); reg[r] = v & 3; }
  }
  bool read(uint8_t *d, size_t n) override {
    run();
    if (at != 0xFC) return RegisterChip::read(d, n);
    for (size_t i = 0; i < n; i++) {
      d[i] = fifo.empty() ? 0 : fifo[0][i % 4];
      if (i % 4 == 3 && !fifo.empty()) fifo.erase(fifo.begin());
    }
    fifo_reads += n / 4;
    return true;
  }
  uint8_t value(uint8_t r) override {
    if (r == 0xAE) return fifo.size();
    if (r == 0xAF) return fifo.size() >= 4;
    return reg[r];
  }
};
