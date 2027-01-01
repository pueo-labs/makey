#include <Adafruit_LIS3DH.h>
struct TiltPart : I2cPart {
  float ax = NAN, ay = NAN, az = NAN;  // m/s2, NAN without a reading
  explicit TiltPart(uint8_t a) : I2cPart(a, 10) {}
  void forget() override { ax = ay = az = NAN; }
#ifdef MAKEY_SIMULATE
  void update() override { ax = sim_wave(-6, 6, 5); ay = 0; az = sqrtf(96.2f - ax * ax); }
#else
  Adafruit_LIS3DH chip{&bus};
  bool begun = false;

 protected:
  bool start() override {
    uint8_t id;
    i2c_read(address, 0x0F, &id, 1);
    if (id != 0x33) return false;
    // The library's begin() allocates memory each time, so call it only once.
    if (!begun && !(begun = chip.begin(address))) return false;
    i2c_write(address, 0x20, 0x77);  // all axes, 400 readings a second
    i2c_write(address, 0x23, 0x88);  // high resolution, 2 g
    delay(7);
    return true;
  }
  bool poll() override {
    sensors_event_t e;
    if (!chip.getEvent(&e) || bus.failed) return false;
    // Without even gravity, it lost power and came back switched off.
    if (!e.acceleration.x && !e.acceleration.y && !e.acceleration.z) return false;
    ax = e.acceleration.x; ay = e.acceleration.y; az = e.acceleration.z;
    return true;
  }
 public:
#endif
  void report(Print &o) override { if (!isnan(ax)) o.printf(",\"accel\":[%.2f,%.2f,%.2f]", ax, ay, az); }
};
