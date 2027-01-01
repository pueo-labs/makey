#include <Adafruit_APDS9960.h>
// swipe is one of 'U' 'D' 'L' 'R' for one update after a gesture, else 0.
struct GesturePart : Part {
  uint8_t address;
  char swipe = 0;
  explicit GesturePart(uint8_t a) : address(a) {}
#ifdef MAKEY_SIMULATE
  uint32_t last = 0;
  bool begin() override { return ok = true; }
  void update() override {
    swipe = 0;
    if (millis() - last > 4000) { last = millis(); swipe = "ULDR"[(millis() / 4000) % 4]; }
  }
#else
  Adafruit_APDS9960 chip;
  bool begin() override {
    ok = i2c_present(address) && chip.begin(10, APDS9960_AGAIN_4X, address, &Wire);
    if (ok) { chip.enableProximity(true); chip.enableGesture(true); }
    return ok;
  }
  void update() override {
    swipe = 0;
    if (!ok || !chip.gestureValid()) return;
    switch (chip.readGesture()) {
      case APDS9960_UP: swipe = 'U'; break;
      case APDS9960_DOWN: swipe = 'D'; break;
      case APDS9960_LEFT: swipe = 'L'; break;
      case APDS9960_RIGHT: swipe = 'R'; break;
    }
  }
#endif
  void report(Print &o) override { if (swipe) o.printf(",\"swipe\":\"%c\"", swipe); }
};
