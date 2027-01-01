#include <SensirionI2cScd4x.h>
// co2_ppm is 0 without a reading: for the first 6 seconds, and when the part is lost.
struct Co2Part : I2cPart {
  uint16_t co2_ppm = 0;
  float temperature_c = NAN, humidity_pct = NAN;
  explicit Co2Part(uint8_t a) : I2cPart(a, 500) {}
  void forget() override { co2_ppm = 0; temperature_c = humidity_pct = NAN; }
#ifdef MAKEY_SIMULATE
  void update() override { co2_ppm = (uint16_t)sim_wave(450, 1700, 16); temperature_c = 22.5f; humidity_pct = 45; }
#else
  SensirionI2cScd4x chip;
  bool measuring = false;

 protected:
  // It may still be measuring from before a restart. It needs half a second to
  // stop, and the library would block for that, so send the command here and let
  // poll() go on.
  bool start() override {
    chip.begin(bus, address);
    bus.beginTransmission(address);
    bus.write(0x3F);
    bus.write(0x86);
    bus.endTransmission();
    bus.failed = false;
    measuring = false;
    return true;
  }
  bool poll() override {
    if (!measuring) return measuring = chip.startPeriodicMeasurement() == 0;
    bool ready = false;
    if (chip.getDataReadyStatus(ready) != 0) return false;
    if (!ready) return !stuck(15000);
    uint16_t c;
    float t, h;
    if (chip.readMeasurement(c, t, h) != 0 || bus.failed) return false;
    if (c) { co2_ppm = c; temperature_c = t; humidity_pct = h; fresh(); }
    return true;
  }
 public:
#endif
  void report(Print &o) override { if (co2_ppm) o.printf(",\"co2_ppm\":%u", co2_ppm); }
};
