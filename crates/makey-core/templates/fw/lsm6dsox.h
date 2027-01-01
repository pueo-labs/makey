#include <Adafruit_LSM6DSOX.h>
struct MotionPart : Part {
  uint8_t address;
  float ax = 0, ay = 0, az = 0;  // m/s2
  float gx = 0, gy = 0, gz = 0;  // rad/s
  explicit MotionPart(uint8_t a) : address(a) {}
#ifdef MAKEY_SIMULATE
  bool begin() override { return ok = true; }
  void update() override { ax = sim_wave(-6, 6, 5); az = sqrtf(96.2f - ax * ax); }
#else
  Adafruit_LSM6DSOX chip;
  bool begin() override { return ok = i2c_present(address) && chip.begin_I2C(address, &Wire); }
  void update() override {
    sensors_event_t a, g, t;
    if (!ok || !chip.getEvent(&a, &g, &t)) return;
    ax = a.acceleration.x; ay = a.acceleration.y; az = a.acceleration.z;
    gx = g.gyro.x; gy = g.gyro.y; gz = g.gyro.z;
  }
#endif
  void report(Print &o) override { o.printf(",\"accel\":[%.2f,%.2f,%.2f]", ax, ay, az); }
};
