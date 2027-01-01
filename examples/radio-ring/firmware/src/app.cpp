// Radio Ring: one node of a ring that lets SeeFi see where a room blocks radio.
// https://github.com/pueo-labs/SeeFi
//
// Load the same program onto every board, then number each one in the serial
// monitor: `unit 0` on the first, `unit 1` on the next. Node 0 plugs into the
// computer and prints every reading as ts_ms,tx_id,rx_id,rssi_dbm. Lines that
// start with # are for people; SeeFi skips them.
// The turn-taking is in ring.h.
#include "hardware.h"
#include <WiFi.h>
#include <esp_mac.h>
#include <esp_now.h>
#include <esp_random.h>
#include <esp_timer.h>
#include <esp_wifi.h>
#include "ring.h"
#ifdef MAKEY_SIMULATE
#include "room_sim.h"
#endif

// Both must be the same on every board of your ring. If a neighbour has a ring
// too, pick another RING than theirs, and another CHANNEL if you can.
constexpr int RING = 1;     // any number from 0 to 255
constexpr int CHANNEL = 6;  // the quietest of 1, 6 and 11
static_assert(UNITS >= 3 && UNITS <= ring::MAX_NODES, "a ring has 3 to 20 nodes");
static_assert(RING >= 0 && RING <= 255, "RING is 0 to 255");
static_assert(CHANNEL >= 1 && CHANNEL <= 11, "channels above 11 are not allowed everywhere");

static void print_reading(uint64_t ms, int tx, int rx, int dbm) {
  Serial.printf("%llu,%d,%d,%d\n", (unsigned long long)ms, tx, rx, dbm);
}

#ifndef MAKEY_SIMULATE
struct Arrival {
  int64_t at_us;
  int length;
  int8_t dbm;
  uint8_t data[sizeof(ring::Packet)];
};
struct Line {
  int64_t at_us;
  ring::Reading reading;
};
static const uint8_t EVERYONE[6] = {0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF};
static QueueHandle_t arrivals, lines;
static volatile bool in_step = false, mismatch = false;
static volatile uint32_t doubled = 0;

// Runs inside the Wi-Fi driver, so it only notes the time and hands over.
static void on_packet(const esp_now_recv_info_t *info, const uint8_t *data, int length) {
  if (length < 3 || data[0] != 'S' || data[1] != 'R') return;  // another device's
  Arrival a;
  a.at_us = esp_timer_get_time();
  a.dbm = info->rx_ctrl->rssi;
  a.length = length;
  memcpy(a.data, data, min(length, (int)sizeof a.data));
  xQueueSend(arrivals, &a, 0);
}

// Keeps time, so it never prints: a full serial port would hold it up.
static void ring_task(void *) {
  uint8_t mac[6] = {};
  esp_read_mac(mac, ESP_MAC_WIFI_STA);
  static ring::Node node(unit, UNITS, RING, mac[3] << 16 | mac[4] << 8 | mac[5], (uint16_t)esp_random());
  Arrival a;
  ring::Packet out;
  ring::Reading readings[ring::MAX_NODES + 1];
  while (true) {
    if (xQueueReceive(arrivals, &a, 1) == pdTRUE) {
      int n = node.received((uint32_t)a.at_us, a.data, a.length, a.dbm, readings);
      for (int i = 0; i < n && unit == 0; i++) {
        Line line{a.at_us, readings[i]};
        xQueueSend(lines, &line, 0);  // nobody reads the port: drop whole lines
      }
    }
    if (node.due((uint32_t)esp_timer_get_time(), out)) esp_now_send(EVERYONE, (const uint8_t *)&out, sizeof out);
    in_step = node.synced();
    mismatch = node.mismatch();
    doubled = node.doubled();
  }
}

static bool start_radio() {
  arrivals = xQueueCreate(64, sizeof(Arrival));
  lines = xQueueCreate(256, sizeof(Line));
  if (!arrivals || !lines) return false;
  // A sleeping radio misses packets. Say so before the radio starts: when it has
  // started, Arduino sets the sleep mode again to what it was told here.
  WiFi.setSleep(false);
  if (!WiFi.mode(WIFI_STA) || esp_wifi_set_ps(WIFI_PS_NONE) != ESP_OK) return false;
  if (esp_wifi_set_channel(CHANNEL, WIFI_SECOND_CHAN_NONE) != ESP_OK) return false;
  esp_now_peer_info_t peer = {};
  memcpy(peer.peer_addr, EVERYONE, 6);
  peer.channel = CHANNEL;
  peer.ifidx = WIFI_IF_STA;
  if (esp_now_init() != ESP_OK || esp_now_register_recv_cb(on_packet) != ESP_OK || esp_now_add_peer(&peer) != ESP_OK) return false;
  return xTaskCreate(ring_task, "ring", 8192, nullptr, 5, nullptr) == pdPASS;
}

// What a person should fix, every 10 s while it lasts.
static void print_warnings() {
  static uint32_t last = 0;
  uint32_t twins = doubled;
  if ((!twins && !mismatch) || millis() - last < 10000) return;
  last = millis();
  if (__builtin_popcount(twins) > 2) {
    Serial.printf("# WARNING: another ring nearby also uses RING %d. Change RING in app.cpp and load it onto all your boards\n", RING);
  } else {
    for (int i = 0; i < UNITS; i++) {
      if (twins >> i & 1) Serial.printf("# WARNING: two boards are number %d, so its readings are left out. Give one another number\n", i);
    }
  }
  if (mismatch) Serial.println("# WARNING: a board nearby has another version of this program. Load this one onto all your boards");
}
#endif

void app_setup() {
#ifndef MAKEY_SIMULATE
  if (unit < 0) return;  // wait to be numbered
  if (unit == 0) {
    status_lines = false;  // node 0 prints readings only
    if (UNITS > 4) Serial.updateBaudRate(921600);  // for boards with a separate USB chip
  }
  if (!start_radio()) Serial.println("# WARNING: the radio did not start");
#endif
}

void app_loop() {
#ifndef MAKEY_SIMULATE
  static bool was = false;
  if (unit < 0) return;
  Line line;
  uint32_t began = millis();
  while (lines && millis() - began < 20 && xQueueReceive(lines, &line, 0) == pdTRUE) {
    print_reading(line.at_us / 1000, line.reading.tx, line.reading.rx, line.reading.dbm);
  }
  print_warnings();
  if (unit > 0 && in_step != was) {
    was = in_step;
    Serial.println(was ? "In step with node 0" : "Cannot hear the ring");
  }
#endif
}

// The emulator has no radio. So this runs all the nodes at once in a make-believe
// room, and prints what node 0 would print: 8 s empty, then someone stands still.
void app_simulate(uint32_t ms) {
#ifdef MAKEY_SIMULATE
  static sim::Room room(12, 2027);
  static const sim::Point someone{-1.2f, 0.9f};
  static uint64_t now = 0;
  // At most 100 ms at a time. A slow computer then tells the story more slowly,
  // instead of falling further behind with every loop.
  for (uint64_t end = min((uint64_t)ms * 1000, now + 100000); now < end; now += 1000) {
    room.person = now > 8000000 ? &someone : nullptr;
    room.step(now, [](int tx, int rx, int dbm) { print_reading(now / 1000, tx, rx, dbm); });
  }
#endif
}
