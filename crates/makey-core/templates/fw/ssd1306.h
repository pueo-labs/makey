#include <Adafruit_GFX.h>
#include <Adafruit_SSD1306.h>
// 128x64 screen. Draw on .canvas with any Adafruit GFX call, then call show().
struct ScreenPart : Part {
  uint8_t address;
  const char *label;
  GFXcanvas1 canvas{128, 64};
  ScreenPart(const char *l, uint8_t a) : address(a), label(l) {}
  void clear() {
    canvas.fillScreen(0);
    canvas.setTextColor(1);
    canvas.setTextWrap(false);
    canvas.setCursor(0, 0);
  }
  // One line of text, centred. size 1 is 6x8 pixels per character.
  void centered(const String &text, int y, int size) {
    canvas.setTextSize(size);
    int w = text.length() * 6 * size - size;
    canvas.setCursor(max(0, (128 - w) / 2), y);
    canvas.print(text);
  }
#ifdef MAKEY_SIMULATE
  uint32_t last = 0;
  bool begin() override { clear(); return ok = true; }
  void show() {
    if (!sim_wanted && last && millis() - last < 1000) return;
    last = millis();
    String line = String("MAKEY SCREEN ") + label;
    if (sim_wanted) line += String("@") + sim_wanted;
    sim_wanted = nullptr;
    line += " ";
    const uint8_t *b = canvas.getBuffer();
    const char *hex = "0123456789abcdef";
    line.reserve(2100);
    for (int i = 0; i < 1024; i++) { line += hex[b[i] >> 4]; line += hex[b[i] & 15]; }
    Serial.println(line);
  }
#else
  Adafruit_SSD1306 panel{128, 64, &Wire, -1};
  bool begin() override {
    clear();
    return ok = i2c_present(address) && panel.begin(SSD1306_SWITCHCAPVCC, address);
  }
  void show() {
    if (!ok) return;
    panel.clearDisplay();
    panel.drawBitmap(0, 0, canvas.getBuffer(), 128, 64, SSD1306_WHITE);
    panel.display();
  }
#endif
};
