// clicked is true for one update per press. An interrupt watches the pin, so a tap
// during a slow loop still counts.
struct ButtonPart : Part {
  uint8_t pin;
  bool pressed = false, clicked = false;
  Debounce contact;
  explicit ButtonPart(uint8_t p) : pin(p) {}
#ifdef MAKEY_SIMULATE
  bool begin() override { return ok = true; }
  void update() override {
    bool down = millis() % 4000 > 3800;
    clicked = down && !pressed;
    pressed = down;
  }
#else
  static void on_change(void *self) {
    auto *b = (ButtonPart *)self;
    b->contact.change(millis(), digitalRead(b->pin) == LOW);
  }
  bool begin() override {
    pinMode(pin, INPUT_PULLUP);
    attachInterruptArg(pin, on_change, this, CHANGE);
    return ok = true;
  }
  void update() override {
    noInterrupts();
    bool down = digitalRead(pin) == LOW;
    if (down != contact.level) contact.change(millis(), down);
    contact.rest(millis());
    clicked = contact.take();
    pressed = contact.down;
    interrupts();
  }
#endif
  void report(Print &o) override { o.printf(",\"pressed\":%s", pressed ? "true" : "false"); }
};
