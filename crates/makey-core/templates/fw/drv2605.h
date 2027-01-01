#include <Adafruit_DRV2605.h>
// play(1) is a strong click, play(14) a long buzz. Effects 1 to 123 are listed
// in the DRV2605L datasheet.
struct HapticPart : I2cPart {
  explicit HapticPart(uint8_t a) : I2cPart(a, 500) {}
#ifdef MAKEY_SIMULATE
  void play(uint8_t effect) { Serial.printf("MAKEY HAPTIC %u\n", effect); }
#else
  Adafruit_DRV2605 chip;
  void play(uint8_t effect) {
    talk([&] {
      chip.setWaveform(0, effect);
      chip.setWaveform(1, 0);
      chip.go();
      return true;
    });
  }

 protected:
  bool start() override {
    if (!chip.begin(&bus)) return false;
    chip.selectLibrary(1);
    chip.setMode(DRV2605_MODE_INTTRIG);
    return true;
  }
  // After losing power it is in another mode.
  bool poll() override { return chip.readRegister8(DRV2605_REG_MODE) == DRV2605_MODE_INTTRIG; }
#endif
};
