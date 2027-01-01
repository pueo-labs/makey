// Unused, but the libraries mention it.
#pragma once
#include "Arduino.h"
#define SPI_LSBFIRST 0
#define SPI_MSBFIRST 1
#define SPI_MODE0 0
#define SPI_MODE1 1
#define SPI_MODE2 2
#define SPI_MODE3 3
typedef int BitOrder;
struct SPISettings {
  SPISettings(uint32_t = 0, int = 0, int = 0) {}
};
struct SPIClass {
  void begin() {}
  void beginTransaction(SPISettings) {}
  void endTransaction() {}
  uint8_t transfer(uint8_t) { return 0; }
  void transfer(void *, size_t) {}
  void transferBytes(const uint8_t *, uint8_t *, size_t) {}
};
extern SPIClass SPI;
