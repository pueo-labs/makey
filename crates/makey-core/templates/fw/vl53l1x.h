#include <Adafruit_VL53L1X.h>
// mm is -1 when nothing is in range, and without a reading. ok tells them apart.
struct DistancePart : I2cPart {
  int mm = -1;
  explicit DistancePart(uint8_t a) : I2cPart(a, 20) {}
  void forget() override { mm = -1; }
#ifdef MAKEY_SIMULATE
  void update() override { mm = (int)sim_wave(80, 1500, 9); }
#else
  Adafruit_VL53L1X chip;

 protected:
  bool start() override {
    bus.filler = 1;  // the library waits for a 1, with no time limit
    return chip.begin(address, &bus) && chip.startRanging();
  }
  bool poll() override {
    if (!chip.dataReady()) return !stuck(2000);
    int d = chip.distance();
    chip.clearInterrupt();
    if (bus.failed) return false;
    mm = d;
    fresh();
    return true;
  }
 public:
#endif
  void report(Print &o) override { o.printf(",\"mm\":%d", mm); }
};
