// Radio Ring: one node of a ring that lets SeeFi see where a room blocks radio.
// https://github.com/pueo-labs/SeeFi
//
// Load the same program onto every board, then number each one in the serial
// monitor: `unit 0` on the first, `unit 1` on the next. Node 0 plugs into the
// computer and prints every reading as ts_ms,tx_id,rx_id,rssi_dbm.
// The turn-taking is in ring.h.
#include "hardware.h"
#include <WiFi.h>
#include <esp_now.h>
#include <esp_wifi.h>
#include "ring.h"
#ifdef MAKEY_SIMULATE
#include "room_sim.h"
#endif

constexpr int CHANNEL = 6;  // pick the quietest of 1, 6 and 11; the same on every node
static_assert(UNITS >= 3 && UNITS <= ring::MAX_NODES, "a ring has 3 to 20 nodes");

static void print_reading(uint32_t ms, int tx, int rx, int dbm) {
  Serial.printf("%lu,%d,%d,%d\n", (unsigned long)ms, tx, rx, dbm);
}

#ifndef MAKEY_SIMULATE
struct Arrival {
  uint32_t at_us;
  int8_t dbm;
  uint8_t length;
  uint8_t data[sizeof(ring::Packet)];
};
static const uint8_t EVERYONE[6] = {0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF};
static QueueHandle_t arrivals;
static volatile bool in_step = false;

// Runs inside the Wi-Fi driver, so it only notes the time and hands over.
static void on_packet(const esp_now_recv_info_t *info, const uint8_t *data, int length) {
  if (length != sizeof(ring::Packet)) return;
  Arrival a;
  a.at_us = micros();
  a.dbm = info->rx_ctrl->rssi;
  a.length = length;
  memcpy(a.data, data, length);
  xQueueSend(arrivals, &a, 0);
}

static void ring_task(void *) {
  static ring::Node node(unit, UNITS);
  Arrival a;
  ring::Packet out;
  ring::Reading readings[ring::MAX_NODES + 1];
  while (true) {
    if (xQueueReceive(arrivals, &a, 1) == pdTRUE) {
      int n = node.received(a.at_us, a.data, a.length, a.dbm, readings);
      if (unit == 0) for (int i = 0; i < n; i++) print_reading(a.at_us / 1000, readings[i].tx, readings[i].rx, readings[i].dbm);
    }
    if (node.due(micros(), out)) esp_now_send(EVERYONE, (const uint8_t *)&out, sizeof out);
    in_step = node.synced();
  }
}

static void start_radio() {
  arrivals = xQueueCreate(64, sizeof(Arrival));
  WiFi.mode(WIFI_STA);
  esp_wifi_set_ps(WIFI_PS_NONE);  // a sleeping radio misses packets
  esp_wifi_set_channel(CHANNEL, WIFI_SECOND_CHAN_NONE);
  esp_now_peer_info_t peer = {};
  memcpy(peer.peer_addr, EVERYONE, 6);
  peer.channel = CHANNEL;
  if (esp_now_init() != ESP_OK || esp_now_register_recv_cb(on_packet) != ESP_OK || esp_now_add_peer(&peer) != ESP_OK) {
    Serial.println("The radio did not start");
    return;
  }
  xTaskCreate(ring_task, "ring", 8192, nullptr, 5, nullptr);
}
#endif

void app_setup() {
#ifndef MAKEY_SIMULATE
  if (unit < 0) return;  // wait to be numbered
  if (unit == 0) {
    status_lines = false;  // node 0 prints readings only
    if (UNITS > 4) Serial.updateBaudRate(921600);  // for boards with a separate USB chip
  }
  start_radio();
#endif
}

void app_loop() {
#ifndef MAKEY_SIMULATE
  static bool was = false;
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
  room.person = ms > 8000 ? &someone : nullptr;
  for (; now < (uint64_t)ms * 1000; now += 250) {
    room.step(now, [](int tx, int rx, int dbm) { print_reading(now / 1000, tx, rx, dbm); });
  }
#endif
}
