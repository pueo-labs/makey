#include <Adafruit_DRV2605.h>
// play(1) is a strong click, play(14) a long buzz. Effects 1 to 123 are listed
// in the DRV2605L datasheet.
struct HapticPart : Part {
  uint8_t address;
  explicit HapticPart(uint8_t a) : address(a) {}
#ifdef MAKEY_SIMULATE
  bool begin() override { return ok = true; }
  void play(uint8_t effect) { Serial.printf("MAKEY HAPTIC %u\n", effect); }
#else
  Adafruit_DRV2605 chip;
  bool begin() override {
    ok = i2c_present(address) && chip.begin(&Wire);
    if (ok) { chip.selectLibrary(1); chip.setMode(DRV2605_MODE_INTTRIG); }
    return ok;
  }
  void play(uint8_t effect) {
    if (!ok) return;
    chip.setWaveform(0, effect);
    chip.setWaveform(1, 0);
    chip.go();
  }
#endif
};
