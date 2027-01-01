// A small stand-in for the Arduino core, so the real drivers and the real part
// libraries run on a computer. Time is made up: delay() and bus traffic move it on.
#pragma once
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <algorithm>
#include <string>
#define PROGMEM
class __FlashStringHelper;
#define F(x) ((const __FlashStringHelper *)(x))
#define pgm_read_byte(p) (*(const uint8_t *)(p))
#define memcpy_P memcpy
#define radians(d) ((d) * 0.017453292519943295)
#define HEX 16
#define DEC 10
#define PI 3.1415926535897932384626433832795
#define constrain(v, a, b) ((v) < (a) ? (a) : (v) > (b) ? (b) : (v))
#define LOW 0
#define HIGH 1
#define INPUT 1
#define OUTPUT 3
#define INPUT_PULLUP 5
#define INPUT_PULLDOWN 9
#define CHANGE 3
#define LSBFIRST 0
#define MSBFIRST 1
#define digitalPinToPort(p) 0
#define digitalPinToBitMask(p) 0
#define portOutputRegister(p) ((volatile uint32_t *)nullptr)
#define portInputRegister(p) ((volatile uint32_t *)nullptr)
typedef bool boolean;
typedef uint8_t byte;
using std::max;
using std::min;
template <typename A, typename B> auto min(A a, B b) { return std::min<std::common_type_t<A, B>>(a, b); }
template <typename A, typename B> auto max(A a, B b) { return std::max<std::common_type_t<A, B>>(a, b); }

extern uint64_t now_us;
inline uint32_t micros() { return now_us; }
inline uint32_t millis() { return now_us / 1000; }
inline void delayMicroseconds(uint32_t us) { now_us += us; }
inline void delay(uint32_t ms) { now_us += (uint64_t)ms * 1000; }
inline void yield() {}
inline void noInterrupts() {}
inline void interrupts() {}
inline long map(long v, long a, long b, long c, long d) { return (v - a) * (d - c) / (b - a) + c; }

extern int pin_level[64];
extern void (*pin_isr[64])(void *);
extern void *pin_arg[64];
inline void pinMode(uint8_t, uint8_t) {}
inline int digitalRead(uint8_t pin) { return pin_level[pin]; }
inline void digitalWrite(uint8_t pin, int v) { pin_level[pin] = v; }
inline void tone(uint8_t, unsigned, unsigned = 0) {}
inline void attachInterruptArg(uint8_t pin, void (*f)(void *), void *arg, int) {
  pin_isr[pin] = f;
  pin_arg[pin] = arg;
}

struct String : std::string {
  String() {}
  String(const char *s) : std::string(s) {}
  String(const std::string &s) : std::string(s) {}
  explicit String(char c) : std::string(1, c) {}
  explicit String(int v) : std::string(std::to_string(v)) {}
  explicit String(unsigned v) : std::string(std::to_string(v)) {}
  explicit String(long v) : std::string(std::to_string(v)) {}
  explicit String(unsigned long v) : std::string(std::to_string(v)) {}
  explicit String(double v, int places = 2) {
    char b[40];
    snprintf(b, sizeof b, "%.*f", places, v);
    assign(b);
  }
};
inline String operator+(const String &a, const String &b) { return (const std::string &)a + (const std::string &)b; }
inline String operator+(const String &a, const char *b) { return (const std::string &)a + b; }
inline String operator+(const char *a, const String &b) { return a + (const std::string &)b; }

struct Print {
  virtual ~Print() {}
  virtual size_t write(uint8_t) = 0;
  virtual size_t write(const uint8_t *b, size_t n) {
    for (size_t i = 0; i < n; i++) write(b[i]);
    return n;
  }
  size_t print(const char *s) { return write((const uint8_t *)s, strlen(s)); }
  size_t print(const __FlashStringHelper *s) { return print((const char *)s); }
  size_t print(const String &s) { return print(s.c_str()); }
  size_t print(char c) { return write((uint8_t)c); }
  size_t print(long v, int base = DEC) { return printf(base == HEX ? "%lX" : "%ld", v); }
  size_t print(int v, int base = DEC) { return print((long)v, base); }
  size_t print(unsigned v, int base = DEC) { return print((long)v, base); }
  size_t print(unsigned long v, int base = DEC) { return print((long)v, base); }
  size_t print(double v, int places = 2) { return printf("%.*f", places, v); }
  template <typename... A> size_t println(A... a) { return print(a...) + print("\n"); }
  size_t println() { return print("\n"); }
  template <typename... A> size_t printf(const char *f, A... a) {
    char b[300];
    snprintf(b, sizeof b, f, a...);
    return print(b);
  }
};
struct Stream : Print {
  virtual int available() = 0;
  virtual int read() = 0;
  virtual int peek() { return -1; }
  virtual void flush() {}
};
struct FakeSerial : Stream {
  std::string out, in;
  bool open = false;  // a monitor is connected, as native USB reports it
  void begin(int) {}
  operator bool() const { return open; }
  size_t write(uint8_t c) override { out += (char)c; return 1; }
  using Print::write;
  int available() override { return in.size(); }
  int read() override {
    int c = in.empty() ? -1 : (uint8_t)in[0];
    if (!in.empty()) in.erase(0, 1);
    return c;
  }
};
extern FakeSerial Serial;
struct FakeEsp {
  bool restarted = false;
  void restart() { restarted = true; }
};
extern FakeEsp ESP;
