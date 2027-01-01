#include <Adafruit_VL53L1X.h>
// mm is -1 when nothing is in range.
struct DistancePart : Part {
  uint8_t address;
  int mm = -1;
  explicit DistancePart(uint8_t a) : address(a) {}
#ifdef MAKEY_SIMULATE
  bool begin() override { return ok = true; }
  void update() override { mm = (int)sim_wave(80, 1500, 9); }
#else
  Adafruit_VL53L1X chip;
  bool begin() override { return ok = i2c_present(address) && chip.begin(address, &Wire) && chip.startRanging(); }
  void update() override {
    if (!ok || !chip.dataReady()) return;
    mm = chip.distance();
    chip.clearInterrupt();
  }
#endif
  void report(Print &o) override { o.printf(",\"mm\":%d", mm); }
};
