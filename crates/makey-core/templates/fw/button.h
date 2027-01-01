// clicked is true for one update when the button goes down.
struct ButtonPart : Part {
  uint8_t pin;
  bool pressed = false, clicked = false;
  uint32_t changed = 0;
  explicit ButtonPart(uint8_t p) : pin(p) {}
  bool begin() override { pinMode(pin, INPUT_PULLUP); return ok = true; }
  void update() override {
#ifdef MAKEY_SIMULATE
    bool down = millis() % 4000 > 3800;
#else
    bool down = digitalRead(pin) == LOW;
#endif
    clicked = false;
    if (down != pressed && millis() - changed > 25) {
      changed = millis();
      pressed = down;
      clicked = down;
    }
  }
  void report(Print &o) override { o.printf(",\"pressed\":%s", pressed ? "true" : "false"); }
};
