#include <Adafruit_LIS3DH.h>
struct TiltPart : Part {
  uint8_t address;
  float ax = 0, ay = 0, az = 0;  // m/s2
  explicit TiltPart(uint8_t a) : address(a) {}
#ifdef MAKEY_SIMULATE
  bool begin() override { return ok = true; }
  void update() override { ax = sim_wave(-6, 6, 5); az = sqrtf(96.2f - ax * ax); }
#else
  Adafruit_LIS3DH chip{&Wire};
  bool begin() override { return ok = i2c_present(address) && chip.begin(address); }
  void update() override {
    sensors_event_t e;
    if (ok && chip.getEvent(&e)) { ax = e.acceleration.x; ay = e.acceleration.y; az = e.acceleration.z; }
  }
#endif
  void report(Print &o) override { o.printf(",\"accel\":[%.2f,%.2f,%.2f]", ax, ay, az); }
};
