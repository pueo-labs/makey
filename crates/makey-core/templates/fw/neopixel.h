#include <Adafruit_NeoPixel.h>
// Brightness is capped so the LEDs stay inside the USB power budget.
struct LedsPart : Part {
  uint16_t count;
  uint8_t cap;
  Adafruit_NeoPixel strip;
  LedsPart(uint8_t pin, uint16_t n, uint8_t c) : count(n), cap(c), strip(n, pin, NEO_GRB + NEO_KHZ800) {}
  bool begin() override {
    strip.begin();
    strip.setBrightness(cap);
    show();
    return ok = true;
  }
  // level is 0.0 to 1.0 of the allowed brightness.
  void brightness(float level) { strip.setBrightness((uint8_t)(cap * constrain(level, 0.0f, 1.0f))); }
  void set(uint16_t i, uint8_t r, uint8_t g, uint8_t b) { strip.setPixelColor(i, r, g, b); }
  void fill(uint8_t r, uint8_t g, uint8_t b) { strip.fill(strip.Color(r, g, b)); }
#ifdef MAKEY_SIMULATE
  uint32_t last = 0;
  void show() {
    if (last && millis() - last < 1000) return;
    last = millis() + 1;
    Serial.print("MAKEY LEDS");
    for (uint16_t i = 0; i < count; i++) Serial.printf(" %06lx", (unsigned long)strip.getPixelColor(i));
    Serial.println();
  }
#else
  void show() { strip.show(); }
#endif
};
