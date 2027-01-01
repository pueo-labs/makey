#include <Adafruit_LSM6DSOX.h>
struct MotionPart : I2cPart {
  float ax = NAN, ay = NAN, az = NAN;  // m/s2, NAN without a reading
  float gx = NAN, gy = NAN, gz = NAN;  // rad/s
  explicit MotionPart(uint8_t a) : I2cPart(a, 10) {}
  void forget() override { ax = ay = az = gx = gy = gz = NAN; }
#ifdef MAKEY_SIMULATE
  void update() override { ax = sim_wave(-6, 6, 5); ay = 0; az = sqrtf(96.2f - ax * ax); gx = gy = gz = 0; }
#else
  Adafruit_LSM6DSOX chip;

 protected:
  bool start() override {
    if (!chip.begin_I2C(address, &bus)) return false;
    bus.failed = false;  // it may not answer while it resets, so check the result instead
    return chip.getAccelDataRate() == LSM6DS_RATE_104_HZ && chip.getGyroDataRate() == LSM6DS_RATE_104_HZ;
  }
  bool poll() override {
    sensors_event_t a, g, t;
    if (!chip.getEvent(&a, &g, &t) || bus.failed) return false;
    // Without even gravity, it lost power and came back switched off.
    if (!a.acceleration.x && !a.acceleration.y && !a.acceleration.z) return false;
    ax = a.acceleration.x; ay = a.acceleration.y; az = a.acceleration.z;
    gx = g.gyro.x; gy = g.gyro.y; gz = g.gyro.z;
    return true;
  }
 public:
#endif
  void report(Print &o) override { if (!isnan(ax)) o.printf(",\"accel\":[%.2f,%.2f,%.2f]", ax, ay, az); }
};
