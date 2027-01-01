#include <Adafruit_SHT4x.h>
struct ClimatePart : Part {
  uint8_t address;
  float temperature_c = NAN, humidity_pct = NAN;
  explicit ClimatePart(uint8_t a) : address(a) {}
#ifdef MAKEY_SIMULATE
  bool begin() override { return ok = true; }
  void update() override { temperature_c = sim_wave(19, 26, 20); humidity_pct = sim_wave(38, 62, 31); }
#else
  Adafruit_SHT4x chip;
  uint32_t last = 0;
  bool begin() override { return ok = i2c_present(address) && chip.begin(&Wire); }
  void update() override {
    if (!ok || (last && millis() - last < 1000)) return;
    last = millis();
    sensors_event_t h, t;
    if (chip.getEvent(&h, &t)) { temperature_c = t.temperature; humidity_pct = h.relative_humidity; }
  }
#endif
  void report(Print &o) override {
    if (!isnan(temperature_c)) o.printf(",\"temperature_c\":%.2f,\"humidity_pct\":%.1f", temperature_c, humidity_pct);
  }
};
