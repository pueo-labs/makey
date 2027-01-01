#pragma once
#include <map>
#include <string>
struct Preferences {
  std::map<std::string, int> v;
  void begin(const char *, bool) {}
  int getInt(const char *k, int d) { return v.count(k) ? v[k] : d; }
  void putInt(const char *k, int x) { v[k] = x; }
};
