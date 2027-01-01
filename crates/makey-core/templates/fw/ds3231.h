#include <RTClib.h>
// Set to the compile time the first time it is powered with a fresh coin cell.
struct ClockPart : Part {
  uint8_t address;
  DateTime now{2027, 1, 1, 9, 0, 0};
  explicit ClockPart(uint8_t a) : address(a) {}
#ifdef MAKEY_SIMULATE
  bool begin() override { return ok = true; }
  void update() override { now = DateTime(2027, 1, 1, 9, 0, 0) + TimeSpan(millis() / 1000); }
#else
  RTC_DS3231 chip;
  bool begin() override {
    ok = i2c_present(address) && chip.begin(&Wire);
    if (ok && chip.lostPower()) chip.adjust(DateTime(F(__DATE__), F(__TIME__)));
    return ok;
  }
  void update() override { if (ok) now = chip.now(); }
#endif
  void report(Print &o) override { o.printf(",\"time\":\"%02d:%02d:%02d\"", now.hour(), now.minute(), now.second()); }
};
