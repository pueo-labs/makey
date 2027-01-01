#include <SensirionI2cScd4x.h>
// co2_ppm stays 0 until the first reading, about 5 seconds after power-on.
struct Co2Part : Part {
  uint8_t address;
  uint16_t co2_ppm = 0;
  float temperature_c = NAN, humidity_pct = NAN;
  explicit Co2Part(uint8_t a) : address(a) {}
#ifdef MAKEY_SIMULATE
  bool begin() override { return ok = true; }
  void update() override { co2_ppm = (uint16_t)sim_wave(450, 1700, 16); temperature_c = 22.5f; humidity_pct = 45; }
#else
  SensirionI2cScd4x chip;
  bool begin() override {
    if (!i2c_present(address)) return ok = false;
    chip.begin(Wire, address);
    chip.stopPeriodicMeasurement();
    delay(500);
    return ok = chip.startPeriodicMeasurement() == 0;
  }
  void update() override {
    bool ready = false;
    if (!ok || chip.getDataReadyStatus(ready) != 0 || !ready) return;
    uint16_t c;
    float t, h;
    if (chip.readMeasurement(c, t, h) == 0 && c != 0) { co2_ppm = c; temperature_c = t; humidity_pct = h; }
  }
#endif
  void report(Print &o) override { if (co2_ppm) o.printf(",\"co2_ppm\":%u", co2_ppm); }
};
