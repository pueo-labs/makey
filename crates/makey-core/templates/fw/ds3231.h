#include <RTClib.h>
// now is the time, but only while set is true. A new clock, or one whose coin cell
// ran out, does not know the time: set is false until someone types
// `time 2027-01-01 09:00:00` in the serial monitor.
struct ClockPart : I2cPart {
  DateTime now{2000, 1, 1, 0, 0, 0};
  bool set = false;
  explicit ClockPart(uint8_t a) : I2cPart(a, 200) {}
  void forget() override { set = false; }

  bool command(const char *line, Print &o) override {
    if (strcmp(line, "time") && strncmp(line, "time ", 5)) return false;
    int y, mo, d, h, mi, s = 0;
    if (sscanf(line, "time %d-%d-%d %d:%d:%d", &y, &mo, &d, &h, &mi, &s) >= 5) {
      bool real = y >= 2020 && y < 2100 && mo >= 1 && mo <= 12 && d >= 1 && d <= 31 && h >= 0 && h < 24 &&
                  mi >= 0 && mi < 60 && s >= 0 && s < 60 && DateTime(y, mo, d, h, mi, s).isValid();
      if (!real) o.println("MAKEY TIME there is no such date or time");
      else if (!save(DateTime(y, mo, d, h, mi, s))) o.println("MAKEY TIME not saved. Check the clock's cable");
    }
    if (set) o.printf("MAKEY TIME %04d-%02d-%02d %02d:%02d:%02d\n", now.year(), now.month(), now.day(), now.hour(), now.minute(), now.second());
    else o.println("MAKEY TIME not set. Type: time 2027-01-01 09:00:00");
    return true;
  }
  void report(Print &o) override {
    if (set) o.printf(",\"time\":\"%02d:%02d:%02d\"", now.hour(), now.minute(), now.second());
    else o.print(",\"time\":\"not set\"");
  }
#ifdef MAKEY_SIMULATE
  DateTime from{2027, 1, 1, 9, 0, 0};
  uint32_t from_ms = 0;
  bool begin() override { return ok = set = true; }
  void update() override { now = from + TimeSpan((millis() - from_ms) / 1000); }
  bool save(const DateTime &t) { now = from = t; from_ms = millis(); return true; }
#else
  RTC_DS3231 chip;
  bool save(const DateTime &t) {
    bool saved = false;
    talk([&] {
      chip.adjust(t);
      int32_t off = (chip.now() - t).totalseconds();
      saved = !chip.lostPower() && off >= 0 && off <= 2 && !bus.failed;
      return true;
    });
    if (saved) now = t;
    set = saved || (set && ok);
    return saved;
  }

 protected:
  bool start() override {
    if (!chip.begin(&bus)) return false;
    set = !chip.lostPower();
    return !set || poll();
  }
  bool poll() override {
    if (!set) return i2c_present(address);
    DateTime t = chip.now();
    bool real = !bus.failed && t.month() >= 1 && t.month() <= 12 && t.isValid();
    if (real) now = t;
    return real;
  }
#endif
};
