// Window Minder
// Idea: Tells me when to open a window
//
// Shows CO2 and a clear instruction. Turn the knob to set the alert level,
// press it to see the last stretch of readings as a graph.
#include "hardware.h"

static int limit_ppm = 1000;       // "open a window" above this
static bool stuffy = false;        // stays on until the air is clearly better
static bool graph = false;
static uint16_t history[128];      // one reading per column, newest last; 0 is a gap
static uint32_t limit_shown = 0;   // when the knob last moved

void app_setup() {}

static void remember() {
  static uint32_t last = 0;
  uint32_t every = MAKEY_SIMULATED ? 200 : 60000;  // a bit over two hours on screen
  if (last && millis() - last < every) return;
  last = millis();
  memmove(history, history + 1, sizeof(history) - sizeof(history[0]));
  history[127] = air.co2_ppm;
}

static int graph_y(int ppm) { return constrain(map(ppm, 400, 2000, 63, 12), 12, 63); }

// What to say instead of a number, when there is none.
static const char *trouble() { return !air.ok ? "Check CO2 cable" : !air.co2_ppm ? "Warming up" : nullptr; }

static void draw_graph() {
  screen.centered(trouble() ? String(trouble()) : String(air.co2_ppm) + " ppm", 0, 1);
  for (int x = 0; x < 128; x++)
    if (history[x]) screen.canvas.drawFastVLine(x, graph_y(history[x]), 64 - graph_y(history[x]), 1);
  for (int x = 0; x < 128; x += 4) screen.canvas.drawPixel(x, graph_y(limit_ppm), !screen.canvas.getPixel(x, graph_y(limit_ppm)));
}

static void draw_now() {
  if (limit_shown && millis() - limit_shown < 1500) {
    screen.centered("Alert above", 8, 1);
    screen.centered(String(limit_ppm), 24, 3);
    screen.centered("ppm", 54, 1);
    return;
  }
  if (trouble()) {
    screen.centered(trouble(), 28, 1);
    return;
  }
  screen.centered(String(air.co2_ppm), 4, 4);
  if (stuffy) {
    screen.canvas.fillRect(0, 46, 128, 18, 1);
    screen.canvas.setTextColor(0);
    screen.centered("OPEN A WINDOW", 51, 1);
  } else {
    screen.centered(dial.ok ? "Air is fine" : "Check knob cable", 51, 1);
  }
}

void app_loop() {
  if (dial.clicked) graph = !graph;
  if (dial.turned) {
    limit_ppm = constrain(limit_ppm + dial.turned * 50, 600, 2000);
    limit_shown = millis();
  }
  if (air.co2_ppm > limit_ppm) stuffy = true;
  if (air.co2_ppm && air.co2_ppm < limit_ppm - 150) stuffy = false;
  remember();

  static uint32_t drawn = 0;
  if (millis() - drawn < 250) return;
  drawn = millis();
  screen.clear();
  if (graph) draw_graph(); else draw_now();
  screen.show();
}

// Test run only: a stuffy evening, a window opened, a look at the graph, and a
// cable that comes loose.
void app_simulate(uint32_t ms) {
  air.co2_ppm = ms < 1500 ? 0 : ms < 5000 ? 720 : ms < 11000 ? 1480 : 690;
  if (ms > 16000) air.lose();
  dial.turned = sim_at(8500) ? 2 : 0;
  dial.clicked = sim_at(14000);
  if (sim_at(700)) sim_snapshot("warming-up");
  if (sim_at(3500)) sim_snapshot("air-is-fine");
  if (sim_at(7000)) sim_snapshot("stuffy");
  if (sim_at(9000)) sim_snapshot("setting-the-alert");
  if (sim_at(12500)) sim_snapshot("window-opened");
  if (sim_at(15000)) sim_snapshot("graph");
  if (sim_at(17000)) sim_snapshot("sensor-unplugged");
}
