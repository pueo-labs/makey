#include <Adafruit_seesaw.h>
// Rotary knob. position counts clicks, turned is the change since the last
// update, clicked is true for one update when the knob is pressed.
// If the knob is lost, position stays where it was and goes on from there.
struct KnobPart : I2cPart {
  int32_t position = 0, turned = 0;
  bool pressed = false, clicked = false;
  explicit KnobPart(uint8_t a) : I2cPart(a, 0) {}
  void forget() override { turned = 0; pressed = clicked = false; }
#ifdef MAKEY_SIMULATE
  // Four clicks one way, a pause, a press, a pause; then four clicks back.
  uint32_t started = 0;
  void update() override {
    if (!started) started = millis();
    uint32_t t = (millis() - started) % 16000, half = t % 8000;
    int32_t clicks = min<uint32_t>(half / 400, 4), pos = t < 8000 ? clicks : 4 - clicks;
    bool down = half > 5000 && half < 5300;
    turned = pos - position;
    position = pos;
    clicked = down && !pressed;
    pressed = down;
  }
#else
  Adafruit_seesaw chip{&bus};
  int32_t zero = 0;
  uint32_t last = 0;
  Debounce contact;

 protected:
  void before() override { turned = 0; clicked = false; }
  bool start() override {
    if (!chip.begin(address)) return false;
    bus.failed = false;  // it does not answer while it resets
    chip.pinMode(24, INPUT_PULLUP);
    chip.setEncoderPosition(1000000);  // a restart, which counts from 0, then stands out
    delay(5);
    zero = position + chip.getEncoderPosition();
    contact = Debounce();
    last = millis();
    return true;
  }
  bool poll() override {
    int32_t count = chip.getEncoderPosition();
    bool down = !chip.digitalRead(24);
    if (bus.failed) return false;
    uint32_t now = millis();
    int32_t moved = (int32_t)((uint32_t)zero - count - position);
    // Nobody turns a knob this fast: the count is garbage, or the knob lost power and
    // began again from 0. Setting it up again keeps position where it is.
    if (abs((int64_t)moved) > 10 + (now - last) / 2) return false;
    last = now;
    turned = moved;
    position += moved;
    if (down != contact.level) contact.change(now, down);
    contact.rest(now);
    clicked = contact.take();
    pressed = contact.down;
    return true;
  }
 public:
#endif
  void report(Print &o) override { o.printf(",\"position\":%ld,\"pressed\":%s", (long)position, pressed ? "true" : "false"); }
};
