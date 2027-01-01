#include <Adafruit_VEML7700.h>
struct LightPart : I2cPart {
  float lux = NAN;  // NAN without a reading
  explicit LightPart(uint8_t a) : I2cPart(a, 250) {}
  void forget() override { lux = NAN; }
#ifdef MAKEY_SIMULATE
  void update() override { lux = sim_wave(5, 600, 12); }
#else
  Adafruit_VEML7700 chip;
  bool begun = false;

 protected:
  bool start() override {
    // The library's begin() allocates memory each time, so call it only once.
    if (!begun) return begun = chip.begin(&bus);
    chip.enable(false);
    chip.setGain(VEML7700_GAIN_1_8);
    chip.setIntegrationTime(VEML7700_IT_100MS, false);
    chip.enable(true);
    return true;
  }
  bool poll() override {
    if (!chip.enabled()) return false;  // it lost power and came back switched off
    float l = chip.readLux(VEML_LUX_NORMAL_NOWAIT);  // the other ways wait 200 ms or more
    if (bus.failed) return false;
    lux = l;
    return true;
  }
 public:
#endif
  void report(Print &o) override { if (!isnan(lux)) o.printf(",\"lux\":%.1f", lux); }
};
