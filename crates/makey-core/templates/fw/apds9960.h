#include <Adafruit_APDS9960.h>
// Finds a swipe in the sensor's brightness readings: up, down, left and right. A hand
// that passes makes one side brighter and then the other. Something that just sits
// there is brighter on one side all the time, so it becomes the new normal.
struct SwipeFinder {
  static constexpr float ENOUGH = 20;  // of 255; weaker than this is noise
  static constexpr uint32_t LONGEST_MS = 1500, NORMAL_MS = 500, QUIET_MS = 50;
  struct Axis {
    float now = 0, normal = 0, high = 0, low = 0;  // high and low: furthest from normal
    uint32_t high_at = 0, low_at = 0;
    void add(float difference, uint32_t n) {
      now += (difference - now) / 4;  // smoothed
      float x = now - normal;
      if (x > high) { high = x; high_at = n; }
      if (x < low) { low = x; low_at = n; }
    }
    float swing() const { return min(high, -low); }
    void restart(float to) { normal = to; high = low = 0; }
  } ud, lr;
  bool busy = false;
  uint32_t n = 0, began = 0, last = 0, still_since = 0, quiet_since = 0;
  float still_ud = 0, still_lr = 0;

  char add(uint8_t u, uint8_t d, uint8_t l, uint8_t r, uint32_t ms) {
    if (!busy) {
      *this = SwipeFinder();
      busy = true;
      began = still_since = quiet_since = ms;
    }
    last = ms;
    n++;
    ud.add((int)u - d, n);
    lr.add((int)l - r, n);
    if (fabsf(ud.now - still_ud) > 8 || fabsf(lr.now - still_lr) > 8) {
      still_ud = ud.now;
      still_lr = lr.now;
      still_since = ms;
    }
    if (fabsf(ud.now - ud.normal) > ENOUGH / 2 || fabsf(lr.now - lr.normal) > ENOUGH / 2) quiet_since = ms;
    // Decide when it is back to normal, or stays as it is, or goes on for too long.
    bool quiet = ms - quiet_since >= QUIET_MS, still = ms - still_since > NORMAL_MS;
    if (!quiet && !still && ms - began <= LONGEST_MS) return 0;
    char found = quiet || still ? swiped() : 0;
    ud.restart(quiet ? ud.normal : ud.now);
    lr.restart(quiet ? lr.normal : lr.now);
    began = ms;
    if (!quiet) still_since = ms;
    return found;
  }
  // Call when no readings come: the hand may have left.
  char idle(uint32_t ms) {
    if (!busy || ms - last < QUIET_MS) return 0;
    busy = false;
    return swiped();
  }
  char swiped() const {
    const Axis &a = ud.swing() > lr.swing() ? ud : lr;
    if (a.swing() < ENOUGH) return 0;
    bool high_first = a.high_at < a.low_at;
    return &a == &ud ? (high_first ? 'U' : 'D') : (high_first ? 'L' : 'R');
  }
};

// swipe is one of 'U' 'D' 'L' 'R' for one update after a gesture, else 0.
struct GesturePart : I2cPart {
  char swipe = 0;
  explicit GesturePart(uint8_t a) : I2cPart(a, 10) {}
  void forget() override { swipe = 0; }
#ifdef MAKEY_SIMULATE
  uint32_t last = 0;
  void update() override {
    swipe = 0;
    if (millis() - last > 4000) { last = millis(); swipe = "ULDR"[(millis() / 4000) % 4]; }
  }
#else
  Adafruit_APDS9960 chip;
  SwipeFinder finder;

 protected:
  void before() override { swipe = 0; }
  // The library keeps the gesture engine on for good and can wait forever in
  // readGesture(). Here the chip turns it on when something is near and off when
  // it leaves, and poll() only takes what is waiting.
  bool start() override {
    if (!chip.begin(10, APDS9960_AGAIN_4X, address, &bus)) return false;
    i2c_write(address, 0x8E, 0x47);  // proximity: 8 pulses of 8 us
    i2c_write(address, 0x8F, 0x09);  // and 4x gain, the maker's test settings
    i2c_write(address, 0xA0, 40);    // near: proximity above this
    i2c_write(address, 0xA1, 30);    // gone: all four sides below this
    i2c_write(address, 0xA3, 0x41);  // 4x gain, 2.8 ms between readings
    i2c_write(address, 0xAB, 0x04);  // start empty
    i2c_write(address, 0x80, 0x45);  // power, proximity and gestures on
    finder = SwipeFinder();
    return true;
  }
  bool poll() override {
    uint8_t waiting, data[64];
    i2c_read(address, 0xAE, &waiting, 1);
    if (bus.failed) return false;
    if (!waiting) {
      uint8_t on;
      i2c_read(address, 0x80, &on, 1);
      if (on != 0x45) return false;  // it lost power and came back switched off
      swipe = finder.idle(millis());
      return true;
    }
    int sets = min<int>(waiting, 16);  // 64 bytes take 6 ms
    i2c_read(address, 0xFC, data, sets * 4);
    if (bus.failed) return false;
    for (int i = 0; i < sets; i++) {
      const uint8_t *s = data + i * 4;
      // Readings are about 4 ms apart.
      if (char c = finder.add(s[0], s[1], s[2], s[3], millis() - 4 * (waiting - 1 - i))) swipe = c;
    }
    return true;
  }
 public:
#endif
  void report(Print &o) override { if (swipe) o.printf(",\"swipe\":\"%c\"", swipe); }
};
