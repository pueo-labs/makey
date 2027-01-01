#include <Adafruit_SHT4x.h>
struct ClimatePart : I2cPart {
  float temperature_c = NAN, humidity_pct = NAN;  // NAN without a reading
  explicit ClimatePart(uint8_t a) : I2cPart(a, 1000) {}
  void forget() override { temperature_c = humidity_pct = NAN; }
#ifdef MAKEY_SIMULATE
  void update() override { temperature_c = sim_wave(19, 26, 20); humidity_pct = sim_wave(38, 62, 31); }
#else
  Adafruit_SHT4x chip;

 protected:
  bool start() override { return chip.begin(&bus) && poll(); }
  bool poll() override {
    sensors_event_t h, t;
    if (!chip.getEvent(&h, &t) || bus.failed) return false;
    temperature_c = t.temperature;
    humidity_pct = h.relative_humidity;
    return true;
  }
 public:
#endif
  void report(Print &o) override {
    if (!isnan(temperature_c)) o.printf(",\"temperature_c\":%.2f,\"humidity_pct\":%.1f", temperature_c, humidity_pct);
  }
};
