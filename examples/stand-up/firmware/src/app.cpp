// Stand Up
// Idea: I sit too long at my desk. I want a little thing that notices when I've been sitting there for ages and nudges me to get up, without being annoying, and I can tell it to shush.
//
// Stand the box on its short edge, knob at the bottom, lid facing your chair,
// leaning back a little so the sensor sees you and not the desk.
//
//   Turn the knob    how long you may sit before a nudge (10 to 120 minutes)
//   Press the knob   shush for 30 minutes; press again to cancel
//   Hold 2 seconds   then step away: five seconds later it learns what an empty
//                    chair looks like. Do this if it counts while you are gone.
//   Leave 3 minutes  counts as a break and starts again from zero
//
// The nudge is silent: the screen blinks slowly, in short bursts.
#include "hardware.h"
#include <Preferences.h>

constexpr uint32_t MINUTE = 60000;
constexpr uint32_t BREAK_MS = 3 * MINUTE;
constexpr uint32_t SHUSH_MS = 30 * MINUTE;
constexpr uint32_t SCREEN_OFF_MS = 10 * MINUTE;  // rest the screen when nobody is there
constexpr int SEAT_MM = 1000;                    // further than this is never "sitting here"
constexpr int CLOSER_MM = 150;                   // a person is at least this much nearer than the empty chair
// A test run is short, so there one real second counts as about 17 minutes.
constexpr uint32_t SPEED = MAKEY_SIMULATED ? 1000 : 1;

static Preferences saved;
static int limit_min = 45;
static int seat_mm = SEAT_MM;
static uint32_t sat_ms = 0, away_ms = BREAK_MS, shush_ms = 0;
static uint32_t limit_shown = 0, note_shown = 0;  // millis() when shown, 0 = not showing
static const char *note = "";
static bool limit_unsaved = false;
static uint32_t learn_at = 0;  // millis() when to learn the empty chair, 0 = not waiting
static bool ever_sat = false;

static void learn_empty_chair() {
  if (!seat.ok) return;  // the screen says so
  seat_mm = seat.mm < 0 ? SEAT_MM : constrain(seat.mm - CLOSER_MM, 100, SEAT_MM);
  // Anything this close is the desk or a hand, not an empty chair.
  bool blocked = seat.mm >= 0 && seat.mm < 350;
  if (blocked) seat_mm = SEAT_MM;
  saved.putInt("seat", seat_mm);
  note = blocked ? "view is blocked" : "empty chair learned";
  note_shown = millis() | 1;
}

static void read_knob() {
  if (dial.turned) {
    limit_min = constrain(limit_min + (int)dial.turned * 5, 10, 120);
    limit_shown = millis() | 1;
    limit_unsaved = true;
  }
  if (limit_shown && millis() - limit_shown > 2000) {
    limit_shown = 0;
    if (limit_unsaved) saved.putInt("limit", limit_min);
    limit_unsaved = false;
  }

  static uint32_t down_at = 0;
  static bool held = false;
  if (dial.clicked) {
    down_at = millis();
    held = false;
  }
  if (dial.pressed && !held && millis() - down_at > 2000) {
    held = true;
    learn_at = (millis() + 5000) | 1;
  }
  if (learn_at && (int32_t)(millis() - learn_at) >= 0) {
    learn_at = 0;
    learn_empty_chair();
  }
  static bool was_pressed = false;
  if (was_pressed && !dial.pressed && !held && dial.ok) shush_ms = shush_ms ? 0 : SHUSH_MS;
  was_pressed = dial.pressed;
}

static void count_time() {
  static uint32_t last = millis();
  uint32_t passed = (millis() - last) * SPEED;
  last = millis();

  shush_ms -= min(shush_ms, passed);
  if (!seat.ok) return;  // a loose cable is neither sitting nor a break
  if (seat.mm >= 0 && seat.mm < seat_mm) {
    sat_ms = min(sat_ms + passed, 999 * MINUTE);
    away_ms = 0;
    ever_sat = true;
  } else {
    away_ms = min(away_ms + passed, 999 * MINUTE);
    if (away_ms >= BREAK_MS) {
      sat_ms = 0;
      shush_ms = 0;
    }
  }
}

// Two slow blinks every 30 seconds; after ten ignored minutes, every 12 seconds.
static bool blink_on(uint32_t over_ms) {
  uint32_t every = MAKEY_SIMULATED ? 2400 : over_ms > 10 * MINUTE ? 12000 : 30000;
  uint32_t t = millis() % every;
  return t < 2400 && t % 1200 < 600;
}

// A little person, 20 wide and 32 tall: arms up, or hands by their sides.
static void person(int x, int y, bool arms_up, int colour) {
  auto &c = screen.canvas;
  c.fillCircle(x + 10, y + 5, 4, colour);
  c.fillRect(x + 9, y + 9, 3, 12, colour);
  int hand = arms_up ? y + 3 : y + 19;
  for (int i = 0; i < 2; i++) {
    c.drawLine(x + 9, y + 12 + i, x + 1, hand + i, colour);
    c.drawLine(x + 11, y + 12 + i, x + 19, hand + i, colour);
    c.drawLine(x + 9 + i, y + 20, x + 4 + i, y + 31, colour);
    c.drawLine(x + 10 + i, y + 20, x + 15 + i, y + 31, colour);
  }
}

static void page(const char *top, const String &big, const char *bottom) {
  screen.centered(top, 4, 1);
  screen.centered(big, 21, 3);
  screen.centered(bottom, 54, 1);
}

static String minutes(uint32_t ms) { return String(ms / MINUTE) + " min"; }

static void draw() {
  auto &c = screen.canvas;
  uint32_t limit_ms = limit_min * MINUTE;
  if (note_shown && millis() - note_shown > 2500) note_shown = 0;

  screen.clear();
  if (!seat.ok) {
    page("seat sensor", "?", "check its cable");
  } else if (learn_at) {
    page("step away", String(max(0, (int)(learn_at - millis())) / 1000 + 1), "learning empty chair");
  } else if (note_shown) {
    screen.centered(note, 28, 1);
  } else if (limit_shown) {
    page("nudge me after", String(limit_min) + " min", "of sitting");
  } else if (away_ms >= SCREEN_OFF_MS) {
    // Nobody here for a while: leave the screen dark.
  } else if (away_ms >= BREAK_MS) {
    person(54, 4, true, 1);
    screen.centered(ever_sat ? "good break" : "ready when you are", 46, 1);
  } else if (shush_ms) {
    page("shushed, back in", minutes(shush_ms + MINUTE - 1), "press to cancel");
  } else if (sat_ms >= limit_ms) {
    bool lit = blink_on(sat_ms - limit_ms);
    if (lit) c.fillScreen(1);
    c.setTextColor(lit ? 0 : 1);
    person(6, 10, lit, lit ? 0 : 1);
    c.setTextSize(2);
    c.setCursor(38, 8);
    c.print("stretch");
    c.setTextSize(1);
    c.setCursor(38, 32);
    c.print("sat " + minutes(sat_ms));
    screen.centered("press to shush", 54, 1);
  } else {
    page(!dial.ok ? "check knob cable" : away_ms ? "paused at" : "sitting for", minutes(sat_ms), "");
    c.drawRect(8, 54, 112, 7, 1);
    c.fillRect(10, 56, (int)(108ULL * sat_ms / limit_ms), 3, 1);
  }
  screen.show();
}

void app_setup() {
  saved.begin("standup", false);
  limit_min = constrain(saved.getInt("limit", limit_min), 10, 120);
  seat_mm = constrain(saved.getInt("seat", seat_mm), 100, SEAT_MM);
}

void app_loop() {
  read_knob();
  count_time();
  static uint32_t drawn = 0;
  if (millis() - drawn < 200) return;
  drawn = millis();
  draw();
}

// Test run only: set an hour, sit too long, shush it, leave, lose the sensor.
void app_simulate(uint32_t ms) {
  seat.mm = ms < 9000 ? 620 : 1800;
  if (ms >= 12000) seat.lose();
  dial.turned = sim_at(1000) ? 3 : 0;
  dial.clicked = sim_at(6000);
  dial.pressed = ms >= 6000 && ms < 6300;
  if (sim_at(1300)) sim_snapshot("choosing-the-limit");
  if (sim_at(3200)) sim_snapshot("sitting");
  if (sim_at(4800)) sim_snapshot("nudge");
  if (sim_at(6700)) sim_snapshot("shushed");
  if (sim_at(9250)) sim_snapshot("good-break");
  if (sim_at(12500)) sim_snapshot("sensor-unplugged");
}
