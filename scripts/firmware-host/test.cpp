// See check-firmware-host.sh. Runs setup() and loop() as the chip would.
#include <malloc.h>
#include <unistd.h>
#include <random>
#include "hardware.h"
#include "button.h"
#include "drv2605.h"
#include "chips.h"

void setup();
void loop();

// ---- The made-up computer chip ----
// The clock in ms goes past its 32-bit limit soon after the start, as it does after
// 49 days.
uint64_t now_us = (0xFFFFFFFFull - 30000) * 1000;
int pin_level[64];
void (*pin_isr[64])(void *);
void *pin_arg[64];
FakeSerial Serial;
FakeEsp ESP;
SPIClass SPI;
TwoWire Wire(0);

// Time on the bus: 9 clocks a byte, and a guess of 60 us for the chip's own work.
Chip *TwoWire::reach(uint8_t a, size_t bytes) {
  if (calls++ == cut_at && cut) cut->plug(false);
  if (blocked) {
    now_us += timeout * 1000;
    return nullptr;
  }
  for (Chip *c : chips)
    if (c->address == a && c->plugged) {
      now_us += 60 + (bytes + 1) * 9 * 1000000ull / clock;
      return c;
    }
  now_us += 60 + 9 * 1000000ull / clock;
  return nullptr;
}
uint8_t TwoWire::endTransmission(bool stop) {
  held = !stop;
  if (held) return 0;
  Chip *c = reach(to, tx.size());
  return c && c->write((const uint8_t *)tx.data(), tx.size()) ? 0 : blocked ? 5 : 2;
}
size_t TwoWire::requestFrom(uint8_t a, size_t n, bool) {
  rx.clear();
  bool first = held;
  held = false;
  Chip *c = reach(a, n + (first ? tx.size() + 1 : 0));
  if (!c || (first && !c->write((const uint8_t *)tx.data(), tx.size()))) return 0;
  std::string data(n, 0);
  if (!c->read((uint8_t *)&data[0], n)) return 0;
  rx = data;
  return n;
}

// ---- The parts ----
static Ssd1306 *c_screen;
static Veml7700 c_sun;
static Apds9960 c_wave;
static Vl53l1x c_far;
static Ltr390 c_uv;
static Sht4x c_air;
static Scd4x c_co2;
static Ds3231 c_hour;
static Lsm6dsox c_move;
static Lis3dh c_tip;
static Drv2605 c_buzz;
static Seesaw c_dial;

// ---- The program ----
static std::function<void()> app = [] {};
static std::string heard;
static HapticPart buzz(0x5A);  // not in the design, which has no power left for it
void app_setup() { buzz.begin(); }
void app_loop() {
  buzz.update();
  app();
}
void app_command(const char *line) { heard = line; }

// ---- Checking ----
static int failures = 0, checks = 0;
static std::string topic;
#define CHECK(x, ...) \
  do { \
    checks++; \
    if (!(x)) { failures++; printf("FAIL %s: %s ", topic.c_str(), #x); printf(" " __VA_ARGS__); puts(""); } \
  } while (0)
static void say(const char *name) {
  topic = name;
  printf("-- %s\n", name);
}

static uint32_t worst_ms;  // the longest loop() since it was last set to 0
static void run(uint32_t ms) {
  uint64_t until = now_us + (uint64_t)ms * 1000;
  while (now_us < until) {
    uint64_t t = now_us;
    loop();
    worst_ms = std::max<uint32_t>(worst_ms, (now_us - t) / 1000);
  }
}
static bool says(const char *text) { return Serial.out.find(text) != std::string::npos; }
static void type(const char *line) {
  Serial.out.clear();
  Serial.in = std::string(line) + "\r\n";
  run(20);
}

struct Row {
  const char *name;
  Chip *chip;
  I2cPart *part;
  std::function<bool()> right, empty;  // the reading is correct; there is none
  uint32_t back_ms;                    // the longest it may take to have a reading again
};
static std::vector<Row> rows;

static bool near(float a, float b) { return fabsf(a - b) <= 0.02f * fabsf(b) + 0.01f; }

static void table() {
  auto nothing = [] { return true; };
  rows.push_back(Row{"screen", c_screen, &screen, [] { return c_screen->on && c_screen->ram[2 * 128 + 10] && !memcmp(c_screen->ram, screen.panel.getBuffer(), 1024); }, nothing, 1200});
  rows.push_back(Row{"light", &c_sun, &sun, [] { return near(sun.lux, c_sun.lux); }, [] { return isnan(sun.lux); }, 1500});
  rows.push_back(Row{"gesture", &c_wave, &wave, [] { return c_wave.reg[0x80] == 0x45 && !(c_wave.reg[0xAB] & 1); }, [] { return !wave.swipe; }, 1200});
  rows.push_back(Row{"distance", &c_far, &far, [] { return far.mm == c_far.mm; }, [] { return far.mm == -1; }, 1500});
  rows.push_back(Row{"uv", &c_uv, &uv, [] { return uv.raw == (int)c_uv.uv; }, [] { return uv.raw == -1; }, 1500});
  rows.push_back(Row{"climate", &c_air, &air, [] { return near(air.temperature_c, 21.5) && near(air.humidity_pct, 40); }, [] { return isnan(air.temperature_c) && isnan(air.humidity_pct); }, 1200});
  rows.push_back(Row{"co2", &c_co2, &co2, [] { return co2.co2_ppm == c_co2.co2 && near(co2.temperature_c, 22); }, [] { return !co2.co2_ppm && isnan(co2.temperature_c); }, 8000});
  rows.push_back(Row{"clock", &c_hour, &hour, [] { return hour.set; }, [] { return !hour.set; }, 1200});
  rows.push_back(Row{"motion", &c_move, &move, [] { return near(move.az, 9.80665) && near(move.ax, 0); }, [] { return isnan(move.az) && isnan(move.gx); }, 1200});
  rows.push_back(Row{"tilt", &c_tip, &tip, [] { return near(tip.az, 9.80665); }, [] { return isnan(tip.az); }, 1200});
  rows.push_back(Row{"haptic", &c_buzz, &buzz, [] { int n = c_buzz.plays; buzz.play(1); return c_buzz.plays == n + 1; }, nothing, 1200});
  rows.push_back(Row{"knob", &c_dial, &dial, [] { return !dial.pressed; }, [] { return !dial.pressed && !dial.turned; }, 1300});
}

static void test_start() {
  say("start");
  c_hour.reg[0x0F] = 0;  // this clock was set before
  setup();
  CHECK(says("MAKEY READY every-part missing=0"), "%s", Serial.out.c_str());
  CHECK(says("MAKEY PART co2 0x62 ok"));
  run(8000);
  CHECK(c_screen->on, "screen");
  screen.canvas.fillRect(10, 20, 30, 15, 1);
  screen.show();
  for (auto &r : rows) CHECK(r.part->ok && r.right(), "%s", r.name);
}

static void draw_often() {
  static uint32_t drawn;
  if (millis() - drawn < 250) return;
  drawn = millis();
  screen.show();
}

static void test_speed() {
  say("loop speed, without the program's own work");
  long loops = 0;
  app = [&] { loops++; };
  worst_ms = 0;
  run(10000);
  printf("   all 12 parts: %ld loops a second, longest %u ms\n", loops / 10, worst_ms);
  CHECK(loops / 10 > 50);
  CHECK(worst_ms < 30, "%u", worst_ms);
  for (auto &r : rows) {
    for (auto &o : rows) o.chip->plug(&o == &r);
    run(3000);
    loops = 0;
    worst_ms = 0;
    run(10000);
    printf("   only %-9s %ld loops a second, longest %u ms\n", r.name, loops / 10, worst_ms);
  }
  for (auto &o : rows) o.chip->plug(o.part == &screen || o.part == &co2 || o.part == &dial);
  app = [&] { loops++; draw_often(); };
  run(3000);
  loops = 0;
  worst_ms = 0;
  run(10000);
  printf("   screen, co2 and knob, drawing 4 times a second: %ld loops a second, longest %u ms\n", loops / 10, worst_ms);
  uint64_t t = now_us;
  for (auto &o : rows) o.chip->plug(true);
  app = [] {};
  run(9000);
  t = now_us;
  screen.show();
  printf("   screen.show() takes %u ms\n", (unsigned)(now_us - t) / 1000);
  for (auto &r : rows) CHECK(r.part->ok && r.right(), "%s", r.name);
}

static void test_unplug() {
  say("a pulled cable, then plugged in again");
  for (auto &r : rows) {
    r.chip->plug(false);
    worst_ms = 0;
    uint64_t t = now_us;
    while (r.part->ok && now_us - t < 5000000) run(1);
    uint32_t gone = (now_us - t) / 1000;
    CHECK(!r.part->ok && gone <= 1300, "%s after %u ms", r.name, gone);
    CHECK(r.empty(), "%s", r.name);
    for (auto &o : rows) CHECK(&o == &r || o.part->ok, "%s took %s with it", r.name, o.name);
    run(3000);
    CHECK(!r.part->ok && r.empty(), "%s", r.name);
    uint32_t blocked = worst_ms;
    worst_ms = 0;
    r.chip->plug(true);
    t = now_us;
    while (!(r.part->ok && r.right()) && now_us - t < 20000000) run(1);
    uint32_t back = (now_us - t) / 1000;
    CHECK(back <= r.back_ms, "%s after %u ms", r.name, back);
    CHECK(blocked < 40 && worst_ms < 250, "%s %u %u", r.name, blocked, worst_ms);
    printf("   %-9s lost after %4u ms (longest loop %2u ms), reading again after %4u ms (longest loop %3u ms)\n", r.name, gone, blocked, back, worst_ms);
  }
}

// Power is gone for a moment, too short to call the part lost. It must still be set
// up again, or it would show nonsense for ever.
static void test_blip() {
  say("a loose cable, for 5 to 150 ms");
  app = draw_often;
  for (auto &r : rows)
    for (int ms : {5, 30, 60, 100, 150}) {
      r.chip->plug(false);
      run(ms);
      r.chip->plug(true);
      run(r.back_ms + 2500);
      CHECK(r.part->ok, "%s %d ms", r.name, ms);
      CHECK(r.right(), "%s shows nonsense after a gap of %d ms", r.name, ms);
    }
  app = [] {};
}

// Pulls the cable at each single transfer, also in the middle of setting up.
static void test_cut_anywhere() {
  say("a cable pulled at any moment");
  for (auto &r : rows) {
    worst_ms = 0;
    int cuts = 0;
    for (int at = 0; at < 260; at += at < 60 ? 1 : 7) {
      r.chip->plug(false);
      run(1200);
      r.chip->plug(true);
      Wire.cut = r.chip;
      Wire.cut_at = Wire.calls + at;
      for (int i = 0; i < 300 && r.chip->plugged; i++) run(5);
      cuts += !r.chip->plugged;
      run(1400);
      Wire.cut = nullptr;
      CHECK(r.chip->plugged || (!r.part->ok && r.empty()), "%s at %d", r.name, at);
    }
    r.chip->plug(true);
    run(9000);
    CHECK(r.part->ok && r.right(), "%s", r.name);
    CHECK(worst_ms <= 300, "%s blocked for %u ms", r.name, worst_ms);
    CHECK(cuts > 50, "%s %d", r.name, cuts);
    printf("   %-9s %d cuts, longest loop %u ms\n", r.name, cuts, worst_ms);
  }
}

static void test_blocked() {
  say("the whole bus blocked");
  app = draw_often;
  Wire.blocked = true;
  worst_ms = 0;
  run(2500);
  uint32_t first = worst_ms;
  worst_ms = 0;
  run(5000);
  for (auto &r : rows) CHECK(!r.part->ok && r.empty(), "%s", r.name);
  printf("   longest loop %u ms at first, then %u ms\n", first, worst_ms);
  CHECK(first <= 350 && worst_ms <= 350);
  Wire.blocked = false;
  run(9000);
  app = [] {};
  for (auto &r : rows) CHECK(r.part->ok && r.right(), "%s", r.name);
}

static void test_stuck() {
  say("a part that answers but has no reading");
  c_co2.dead = c_far.dead = true;
  run(18000);
  CHECK(!co2.co2_ppm && far.mm == -1);
  worst_ms = 0;
  run(20000);
  printf("   longest loop %u ms\n", worst_ms);
  CHECK(worst_ms <= 330);
  c_co2.dead = c_far.dead = false;
  run(25000);
  CHECK(co2.co2_ppm && far.mm == c_far.mm && co2.ok && far.ok);
}

static void test_memory() {
  say("memory, after 200 pulled cables each");
  for (int i = 0; i < 210; i++) {
    static size_t before;
    if (i == 10) before = mallinfo2().uordblks;
    for (auto &r : rows) r.chip->plug(false);
    run(1500);
    for (auto &r : rows) r.chip->plug(true);
    run(1500);
    Serial.out.clear();
    if (i < 209) continue;
    long grown = (long)mallinfo2().uordblks - (long)before;
    printf("   %ld bytes more in use\n", grown);
    CHECK(grown < 2000, "%ld", grown);
  }
  run(9000);
}

static void test_knob() {
  say("knob");
  int32_t start = dial.position, sum = 0, biggest = 0, clicks = 0;
  app = [&] {
    sum += dial.turned;
    biggest = std::max<int32_t>(biggest, abs(dial.turned));
    clicks += dial.clicked;
  };
  for (int i = 0; i < 40; i++) { c_dial.count -= 1; run(20); }  // the library counts the other way
  CHECK(dial.position == start + 40 && sum == 40, "%d %d", (int)dial.position, (int)sum);
  c_dial.garbage = 1;
  run(100);
  c_dial.garbage = 3;
  run(100);
  c_dial.count = 0;  // the board reset without anyone noticing
  run(100);
  c_dial.plug(false);
  run(3000);
  CHECK(dial.position == start + 40);
  c_dial.plug(true);
  run(3000);
  CHECK(dial.position == start + 40 && sum == 40 && biggest == 1, "%d %d %d", (int)dial.position, (int)sum, (int)biggest);
  for (int i = 0; i < 5; i++) { c_dial.count += 1; run(20); }
  CHECK(dial.position == start + 35 && sum == 35);
  // A program that takes 200 ms a loop, and a quick spin.
  app = [&] { delay(200); sum += dial.turned; };
  run(1000);
  c_dial.count -= 30;
  run(1000);
  CHECK(sum == 65, "%d", (int)sum);
  app = [&] { clicks += dial.clicked; };
  clicks = 0;
  for (int i = 0; i < 3; i++) {
    c_dial.down = true; run(6);
    c_dial.down = false; run(6);  // contacts chatter
    c_dial.down = true; run(150);
    CHECK(dial.pressed);
    c_dial.down = false; run(150);
  }
  CHECK(clicks == 3 && !dial.pressed, "%d", (int)clicks);
  // Short power dips. The second comes before the knob has been turned again.
  int32_t before = dial.position;
  for (int i = 0; i < 2; i++) {
    c_dial.power_on();
    run(500);
    CHECK(c_dial.pull_up && !dial.pressed && dial.position == before, "dip %d", i);
  }
  app = [] {};
}

static ButtonPart button(5);
static void contact(bool down) {
  pin_level[5] = !down;
  pin_isr[5](pin_arg[5]);
}
static void press(bool down) {  // with 4 ms of chatter
  for (int i = 0; i < 4; i++) {
    contact(down); delayMicroseconds(300);
    contact(!down); delayMicroseconds(700);
  }
  contact(down);
}
static void test_button() {
  say("button");
  pin_level[5] = HIGH;
  button.begin();
  auto count = [](int updates, int every) {
    int n = 0;
    while (updates--) { delay(every); button.update(); n += button.clicked; }
    return n;
  };
  CHECK(count(20, 7) == 0);
  press(true);
  CHECK(count(10, 7) == 1 && button.pressed);
  press(false);
  CHECK(count(10, 7) == 0 && !button.pressed);
  // Three taps of 60 ms while the program is busy for half a second.
  for (int i = 0; i < 3; i++) { press(true); delay(60); press(false); delay(100); }
  CHECK(count(1, 1) == 1);  // one click for each update
  CHECK(count(5, 7) == 2);
  // A spark on the wire is not a press.
  contact(true); delayMicroseconds(20); contact(false);
  CHECK(count(10, 7) == 0);
  // Held down through a slow program.
  press(true);
  CHECK(count(4, 500) == 1 && button.pressed);
  press(false);
  CHECK(count(4, 500) == 0 && !button.pressed);
}

static void test_clock() {
  say("clock");
  c_hour.plug(false);
  c_hour.coin_cell = false;
  run(1500);
  c_hour.plug(true);
  run(2500);
  CHECK(hour.ok && !hour.set, "a clock that lost the time must say so");
  Serial.out.clear();
  run(2100);
  CHECK(says("\"time\":\"not set\""), "%s", Serial.out.c_str());
  type("time");
  CHECK(says("MAKEY TIME not set. Type: time 2027-01-01 09:00:00"));
  for (const char *bad : {"time 2027-13-01 09:00:00", "time 2027-02-30 09:00:00", "time 2027-01-01 25:00:00", "time 1999-01-01 09:00:00", "time -1--1--1 0:0:0"}) {
    type(bad);
    CHECK(says("no such date") && !hour.set, "%s", bad);
  }
  type("time 2027-06-30 23:59:58");
  CHECK(says("MAKEY TIME 2027-06-30 23:59:58") && hour.set, "%s", Serial.out.c_str());
  run(1500);
  CHECK(hour.now.hour() == 23 && hour.now.second() == 59);
  type("time 2028-02-29 09:30");
  CHECK(hour.set && hour.now.year() == 2028 && hour.now.day() == 29 && hour.now.minute() == 30);
  c_hour.coin_cell = true;
  c_hour.plug(false);
  run(1500);
  CHECK(!hour.ok && !hour.set);
  type("time 2027-01-01 09:00:00");
  CHECK(says("not saved") && !hour.set, "%s", Serial.out.c_str());
  c_hour.plug(true);
  run(2500);
  CHECK(hour.set && hour.now.year() == 2028, "the coin cell kept it");
}

static void test_serial() {
  say("serial monitor");
  Serial.out.clear();
  Serial.open = true;
  run(600);
  CHECK(says("MAKEY PART screen 0x3D ok") && says("MAKEY READY every-part missing=0"), "%s", Serial.out.c_str());
  Serial.out.clear();
  run(3000);
  CHECK(!says("MAKEY READY"), "only once");
  c_far.plug(false);
  run(1500);
  type("status");
  CHECK(says("MAKEY PART far 0x29 MISSING") && says("missing=1"), "%s", Serial.out.c_str());
  c_far.plug(true);
  status_lines = false;
  Serial.open = false;
  run(500);
  Serial.out.clear();
  Serial.open = true;
  run(5000);
  CHECK(Serial.out.empty(), "%s", Serial.out.c_str());
  type("status");
  CHECK(says("MAKEY READY"));
  status_lines = true;
  type("hello there");
  CHECK(heard == "hello there");
  type("timer 5");
  CHECK(heard == "timer 5", "%s", heard.c_str());
  type(std::string(500, 'x').c_str());
  type("status");
  CHECK(says("MAKEY READY"));
}

// ---- Gestures ----
// A hand about as wide as the sensor's view passes over it. The side it comes to
// first gets bright first.
static Light swipe_light(char way, double at, double speed, double bright) {
  double x = (at - 0.5) * speed;  // -: on the near side, +: past it
  double near_side = bright * exp(-pow(x + 0.35, 2) * 3), far_side = bright * exp(-pow(x - 0.35, 2) * 3);
  double both = (near_side + far_side) / 2;
  auto c = [](double v) { return (uint8_t)std::min(255.0, v); };
  switch (way) {
    case 'U': return {c(near_side), c(far_side), c(both), c(both * 0.95)};
    case 'D': return {c(far_side), c(near_side), c(both), c(both * 0.95)};
    case 'L': return {c(both), c(both * 0.95), c(near_side), c(far_side)};
    default: return {c(both), c(both * 0.95), c(far_side), c(near_side)};
  }
}
static std::mt19937 rng(2027);
static Light plus(Light a, Light b, int noise) {
  for (int i = 0; i < 4; i++) {
    int v = a[i] + b[i] + (noise ? (int)(rng() % (2 * noise + 1)) - noise : 0);
    a[i] = constrain(v, 0, 255);
  }
  return a;
}
static std::string swipes(uint32_t ms) {
  std::string seen;
  auto keep = app;
  app = [&] { if (wave.swipe) seen += wave.swipe; keep(); };
  run(ms);
  app = keep;
  return seen;
}
static void test_gesture() {
  say("gestures");
  const Light none{}, cup{150, 70, 90, 110};
  int right = 0, all = 0;
  for (Light behind : {none, cup})
    for (int noise : {0, 8})
      for (int slow : {0, 60})
        for (uint32_t length : {150, 300, 600})
          for (char way : {'U', 'D', 'L', 'R'}) {
            app = [slow] { delay(slow); };
            c_wave.scene = [&](uint32_t) { return plus(behind, none, noise); };
            std::string extra = swipes(2000);
            uint32_t from = millis();
            c_wave.scene = [=](uint32_t ms) {
              double at = (double)(ms - from) / length;
              bool there = ms - from < length;
              return plus(behind, there ? swipe_light(way, at, 4, 120) : none, noise);
            };
            std::string seen = swipes(1500);
            all++;
            right += seen == std::string(1, way) && extra.empty();
            CHECK(seen == std::string(1, way) && extra.empty(), "%c in %u ms, background %d, noise %d, slow %d: '%s' '%s'", way, length, behind[0], noise, slow, seen.c_str(), extra.c_str());
          }
  printf("   %d of %d swipes read correctly\n", right, all);
  app = [] {};

  // Things that are not swipes.
  c_wave.scene = [&](uint32_t) { return plus(cup, none, 10); };
  worst_ms = 0;
  std::string seen = swipes(60000);
  CHECK(seen.empty(), "a cup for a minute: '%s'", seen.c_str());
  CHECK(worst_ms < 40, "%u", worst_ms);
  printf("   an uneven reflection for a minute: no swipe, longest loop %u ms\n", worst_ms);
  c_wave.scene = [&](uint32_t) { return plus(none, Light{60, 60, 60, 60}, 15); };
  seen = swipes(60000);
  CHECK(seen.empty(), "noise: '%s'", seen.c_str());
  uint32_t from = millis();
  c_wave.scene = [=](uint32_t ms) { return (ms - from) / 700 % 2 ? cup : none; };
  seen = swipes(20000);
  CHECK(seen.empty(), "a cup put down and taken away: '%s'", seen.c_str());
  c_wave.scene = [](uint32_t) { return Light{}; };
  run(200);
  size_t before = c_wave.fifo_reads;
  run(5000);
  CHECK(c_wave.fifo_reads == before, "nothing near, nothing to read");
}

int main() {
  alarm(120);  // a driver that waits forever must fail, not hang
  setvbuf(stdout, nullptr, _IOLBF, 0);
  static Ssd1306 the_screen(screen.address);
  c_screen = &the_screen;
  table();
  test_start();
  test_speed();
  test_unplug();
  test_blip();
  test_cut_anywhere();
  test_blocked();
  test_stuck();
  test_knob();
  test_button();
  test_clock();
  test_serial();
  test_gesture();
  test_memory();
  printf("%s: %d checks, %d failed\n", failures ? "FAIL" : "ok", checks, failures);
  return failures != 0;
}
