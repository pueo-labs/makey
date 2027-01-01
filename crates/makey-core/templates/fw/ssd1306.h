#include <Adafruit_GFX.h>
#include <Adafruit_SSD1306.h>
// 128x64 screen. Draw on .canvas with any Adafruit GFX call, then call show().
struct ScreenPart : I2cPart {
  const char *label;
  GFXcanvas1 canvas{128, 64};
  ScreenPart(const char *l, uint8_t a) : I2cPart(a, 100), label(l) { clear(); }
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
  Adafruit_SSD1306 panel{128, 64, &bus, -1};
  void show() {
    talk([this] { return draw(); });
  }

 protected:
  // Also shows the last picture again on a screen that was unplugged.
  bool start() override { return panel.begin(SSD1306_SWITCHCAPVCC, address) && draw(); }
  bool poll() override { return i2c_present(address); }
  bool draw() {
    // A screen that lost power for a moment answers but is off, so switch it on each
    // time: charge pump, memory layout, orientation, on.
    for (uint8_t c : {0x8D, 0x14, 0x20, 0x00, 0xA1, 0xC8, 0xAF}) panel.ssd1306_command(c);
    panel.clearDisplay();
    panel.drawBitmap(0, 0, canvas.getBuffer(), 128, 64, SSD1306_WHITE);
    panel.display();
    return true;
  }
#endif
};
