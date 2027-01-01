#include <Adafruit_LTR390.h>
// raw is the sensor's UV count, not a calibrated UV index.
struct UvPart : Part {
  uint8_t address;
  uint32_t raw = 0;
  explicit UvPart(uint8_t a) : address(a) {}
#ifdef MAKEY_SIMULATE
  bool begin() override { return ok = true; }
  void update() override { raw = (uint32_t)sim_wave(0, 900, 14); }
#else
  Adafruit_LTR390 chip;
  bool begin() override {
    ok = i2c_present(address) && chip.begin(&Wire);
    if (ok) chip.setMode(LTR390_MODE_UVS);
    return ok;
  }
  void update() override { if (ok && chip.newDataAvailable()) raw = chip.readUVS(); }
#endif
  void report(Print &o) override { o.printf(",\"uv_raw\":%lu", (unsigned long)raw); }
};
