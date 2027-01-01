#include <Adafruit_VEML7700.h>
struct LightPart : Part {
  uint8_t address;
  float lux = NAN;
  explicit LightPart(uint8_t a) : address(a) {}
#ifdef MAKEY_SIMULATE
  bool begin() override { return ok = true; }
  void update() override { lux = sim_wave(5, 600, 12); }
#else
  Adafruit_VEML7700 chip;
  bool begin() override { return ok = i2c_present(address) && chip.begin(&Wire); }
  void update() override { if (ok) lux = chip.readLux(); }
#endif
  void report(Print &o) override { if (!isnan(lux)) o.printf(",\"lux\":%.1f", lux); }
};
