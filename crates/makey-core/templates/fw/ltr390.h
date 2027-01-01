#include <Adafruit_LTR390.h>
// raw is the sensor's UV count, not a calibrated UV index. -1 without a reading.
struct UvPart : I2cPart {
  int32_t raw = -1;
  explicit UvPart(uint8_t a) : I2cPart(a, 100) {}
  void forget() override { raw = -1; }
#ifdef MAKEY_SIMULATE
  void update() override { raw = (int32_t)sim_wave(0, 900, 14); }
#else
  Adafruit_LTR390 chip;
  bool begun = false;

 protected:
  bool start() override {
    uint8_t id;
    i2c_read(address, LTR390_PART_ID, &id, 1);
    if (id >> 4 != 0xB) return false;
    // The library's begin() allocates memory each time, so call it only once.
    if (!begun && !(begun = chip.begin(&bus))) return false;
    chip.reset();
    bus.failed = false;  // it does not answer the command that resets it
    chip.enable(true);
    chip.setMode(LTR390_MODE_UVS);
    return chip.enabled() && chip.getMode() == LTR390_MODE_UVS;
  }
  bool poll() override {
    if (!chip.newDataAvailable()) return !stuck(2000);
    uint32_t r = chip.readUVS();
    if (bus.failed) return false;
    raw = r;
    fresh();
    return true;
  }
 public:
#endif
  void report(Print &o) override { if (raw >= 0) o.printf(",\"uv_raw\":%ld", (long)raw); }
};
