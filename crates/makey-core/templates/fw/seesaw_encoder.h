#include <Adafruit_seesaw.h>
// Rotary knob. position counts clicks, turned is the change since the last
// update, clicked is true for one update when the knob is pressed.
struct KnobPart : Part {
  uint8_t address;
  int32_t position = 0, turned = 0;
  bool pressed = false, clicked = false;
  explicit KnobPart(uint8_t a) : address(a) {}
  void set(int32_t pos, bool down) {
    turned = pos - position;
    position = pos;
    clicked = down && !pressed;
    pressed = down;
  }
#ifdef MAKEY_SIMULATE
  bool begin() override { return ok = true; }
  // Four clicks one way, a pause, a press, a pause; then four clicks back.
  uint32_t started = 0;
  void update() override {
    if (!started) started = millis();
    uint32_t t = (millis() - started) % 16000, half = t % 8000;
    int32_t clicks = min<uint32_t>(half / 400, 4);
    set(t < 8000 ? clicks : 4 - clicks, half > 5000 && half < 5300);
  }
#else
  Adafruit_seesaw chip{&Wire};
  int32_t zero = 0;
  bool begin() override {
    ok = i2c_present(address) && chip.begin(address);
    if (ok) {
      chip.pinMode(24, INPUT_PULLUP);
      zero = chip.getEncoderPosition();
    }
    return ok;
  }
  void update() override {
    if (ok) set(zero - chip.getEncoderPosition(), !chip.digitalRead(24));
  }
#endif
  void report(Print &o) override { o.printf(",\"position\":%ld,\"pressed\":%s", (long)position, pressed ? "true" : "false"); }
};
