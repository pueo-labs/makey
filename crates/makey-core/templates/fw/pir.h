// present follows the sensor's own hold time. Allow 60 s to settle after power-on.
struct PresencePart : Part {
  uint8_t pin;
  bool present = false;
  explicit PresencePart(uint8_t p) : pin(p) {}
  bool begin() override { pinMode(pin, INPUT); return ok = true; }
  void update() override {
#ifdef MAKEY_SIMULATE
    present = (millis() / 6000) % 2;
#else
    present = digitalRead(pin) == HIGH;
#endif
  }
  void report(Print &o) override { o.printf(",\"present\":%s", present ? "true" : "false"); }
};
