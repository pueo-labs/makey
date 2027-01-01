// The radio ring: who sends when, and who heard whom how loudly.
// Plain C++ with no Arduino in it, so the same code runs on the chip, in the
// emulator and in test/ring_test.cpp.
//
// Time is cut into cycles of one slot per node. Node 0 starts each cycle and is
// the clock for everyone. A node that hears any packet of a new cycle knows when
// that cycle began, sends once in its own slot, and so passes the time on to
// nodes that cannot hear node 0. Nobody sends without having heard the clock
// recently, so a ring without node 0 falls silent.
#pragma once
#include <stdint.h>
#include <string.h>

namespace ring {

constexpr int MAX_NODES = 20;
constexpr uint32_t SLOT_US = 10000;     // 12 nodes: a 120 ms cycle, which SeeFi expects
constexpr uint32_t AIRTIME_US = 800;    // a packet at 1 Mbit/s, sent to received
constexpr uint32_t LOST_CLOCK_US = 2000000;

#pragma pack(push, 1)
struct Packet {
  uint8_t magic[2];             // 'S', 'R'
  uint8_t version;
  uint8_t nodes;                // packets from a ring of another size are ignored
  uint8_t from;
  uint32_t cycle;               // the newest cycle number that came from node 0
  int8_t heard[MAX_NODES];      // dBm since this node's last packet, 0 = nothing
};
#pragma pack(pop)

struct Reading {
  uint8_t tx, rx;
  int8_t dbm;
};

// How much later a is than b, with a clock that wraps around.
inline int32_t later(uint32_t a, uint32_t b) { return (int32_t)(a - b); }

class Node {
 public:
  Node(int id, int nodes) : id_(id), nodes_(nodes) {}

  // Call often with a microsecond clock. True when `out` must be sent now.
  bool due(uint32_t now, Packet &out) {
    if (id_ == 0 && !synced_) {
      synced_ = true;
      start_ = now;
      cycle_ = 1;
      sent_ = false;
    }
    if (!synced_) return false;
    if (id_ != 0 && later(now, heard_clock_) > (int32_t)LOST_CLOCK_US) {
      synced_ = false;
      return false;
    }
    while (later(now, start_ + cycle_us()) >= 0) {
      start_ += cycle_us();
      sent_ = false;
      if (id_ == 0) cycle_++;
    }
    int32_t into = later(now, start_ + id_ * SLOT_US);
    if (sent_ || into < 0) return false;
    sent_ = true;
    if (into > (int32_t)SLOT_US / 2) return false;  // too late: it would reach into the next slot
    out = Packet{{'S', 'R'}, 1, (uint8_t)nodes_, (uint8_t)id_, cycle_, {}};
    memcpy(out.heard, heard_, sizeof heard_);
    memset(heard_, 0, sizeof heard_);
    return true;
  }

  // Call for every packet received. Returns how many readings went into `out`,
  // which needs room for MAX_NODES + 1.
  int received(uint32_t now, const uint8_t *data, int length, int dbm, Reading *out) {
    Packet p;
    if (length != (int)sizeof p) return 0;
    memcpy(&p, data, sizeof p);
    if (p.magic[0] != 'S' || p.magic[1] != 'R' || p.version != 1 || p.nodes != nodes_ || p.from >= nodes_) return 0;
    if (p.from == id_) {  // two nodes have the same number
      twins++;
      return 0;
    }
    if (dbm > -1) dbm = -1;
    if (dbm < -127) dbm = -127;
    heard_[p.from] = (int8_t)dbm;
    // Follow only cycle numbers newer than any seen, so that nodes cannot keep
    // one another going after node 0 stops. A restarted node 0 counts from 1.
    bool restarted = p.from == 0 && later(p.cycle, cycle_) < 0;
    if (id_ != 0 && (!synced_ || restarted || later(p.cycle, cycle_) > 0)) {
      if (synced_ || p.from == 0 || later(p.cycle, cycle_) > 0) {
        cycle_ = p.cycle;
        start_ = now - AIRTIME_US - p.from * SLOT_US;
        heard_clock_ = now;
        synced_ = true;
        sent_ = false;
      }
    }
    int n = 0;
    out[n++] = {p.from, (uint8_t)id_, (int8_t)dbm};
    for (int i = 0; i < nodes_; i++) {
      if (i != p.from && p.heard[i] < 0) out[n++] = {(uint8_t)i, p.from, p.heard[i]};
    }
    return n;
  }

  bool synced() const { return synced_; }
  uint32_t cycle_us() const { return nodes_ * SLOT_US; }
  uint32_t twins = 0;

 private:
  int id_, nodes_;
  bool synced_ = false, sent_ = false;
  uint32_t start_ = 0, heard_clock_ = 0, cycle_ = 0;
  int8_t heard_[MAX_NODES] = {};
};

}  // namespace ring
