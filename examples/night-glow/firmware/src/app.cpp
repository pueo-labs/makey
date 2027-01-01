// Night Glow
// Idea: A lamp that wakes up softly when someone walks by at night
//
// In the dark, movement fades a warm light up, and it fades out again after a
// while. Press the button to keep it on, press again for off, again for auto.
#include "hardware.h"

enum Mode { AUTO, ON, OFF };
static Mode mode_now = AUTO;
static float level = 0;             // 0 to 1, moves slowly towards its target
static uint32_t last_seen = 0;
static bool seen = false;

static const float DARK_LUX = 15;
static const uint32_t STAY_MS = MAKEY_SIMULATED ? 2000 : 45000;
static const float FADE_S = 2.5;

void app_setup() {}

void app_loop() {
  if (mode.clicked) mode_now = (Mode)((mode_now + 1) % 3);
  if (someone.present) { seen = true; last_seen = millis(); }

  // The lamp must not switch itself off with its own light, so darkness only
  // matters while it is dark inside. A missing light sensor counts as dark.
  static bool dark = true;
  if (level < 0.02f) dark = !sun.ok || isnan(sun.lux) || sun.lux < DARK_LUX;

  bool want = mode_now == ON ||
              (mode_now == AUTO && dark && seen && millis() - last_seen < STAY_MS);

  static uint32_t last = millis();
  float step = (millis() - last) / 1000.0f / FADE_S;
  last = millis();
  level = constrain(level + (want ? step : -step), 0.0f, 1.0f);

  glow.brightness(level * level);   // eyes notice small changes in dim light most
  glow.fill(255, 120, 30);
  if (!sun.ok) glow.set(0, 255, 0, 0);  // one red light: check the light sensor's cable
  glow.show();
}

// Test run only: dark, someone walks by, the button is pressed, and the light
// sensor comes loose.
void app_simulate(uint32_t ms) {
  sun.lux = 3;
  if (ms > 16000) sun.lose();
  someone.present = ms > 2000 && ms < 4000;
  mode.clicked = sim_at(13000);
}
