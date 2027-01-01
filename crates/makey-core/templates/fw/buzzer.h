struct BuzzerPart : Part {
  uint8_t pin;
  explicit BuzzerPart(uint8_t p) : pin(p) {}
  bool begin() override { pinMode(pin, OUTPUT); return ok = true; }
#ifdef MAKEY_SIMULATE
  void beep(unsigned hz, unsigned ms) { Serial.printf("MAKEY BEEP %u Hz %u ms\n", hz, ms); }
#else
  void beep(unsigned hz, unsigned ms) { tone(pin, hz, ms); }
#endif
};
