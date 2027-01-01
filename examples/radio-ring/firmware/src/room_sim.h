// A make-believe room for tests: nodes on the walls, one person, one shared
// radio channel. It shows that the protocol and the data format work. It says
// nothing about how well real radios see through real walls.
#pragma once
#include <math.h>
#include <vector>
#include "ring.h"

namespace sim {

struct Point { float x, y; };

// The 12 positions in room.json.
constexpr Point NODES[] = {{-2.85f, -2.35f}, {-0.95f, -2.35f}, {0.95f, -2.35f}, {2.85f, -2.35f},
                           {2.85f, -0.78f}, {2.85f, 0.78f}, {2.85f, 2.35f}, {0.95f, 2.35f},
                           {-0.95f, 2.35f}, {-2.85f, 2.35f}, {-2.85f, 0.78f}, {-2.85f, -0.78f}};

struct Random {
  uint32_t s;
  uint32_t next() { s ^= s << 13; s ^= s >> 17; s ^= s << 5; return s; }
  float unit() { return (next() >> 8) / 16777216.0f; }
  float bell() { float t = 0; for (int i = 0; i < 12; i++) t += unit(); return t - 6; }
};

inline float distance(Point a, Point b) { return hypotf(a.x - b.x, a.y - b.y); }

// Signal strength: weaker with distance, and weaker when a person stands near
// the straight line between the two nodes.
inline float strength(Point a, Point b, const Point *person, Random &r) {
  float d = distance(a, b), dbm = -42 - 20 * log10f(d) + 0.4f * r.bell();
  if (person) dbm -= 7 * expf(-(distance(a, *person) + distance(*person, b) - d) / 0.06f);
  return dbm;
}

class Room {
 public:
  struct Radio {
    ring::Node node;
    int id;
    uint8_t ring;
    uint32_t mac, boot;  // boot: what its microsecond clock said when the room began
    double drift;
    bool on;
    uint64_t busy_until;
  };
  struct Flight { int from; uint64_t start; ring::Packet p; uint64_t spoiled; };  // spoiled: one bit per radio
  struct Waiting { uint64_t until; int from; ring::Packet p; };
  struct Arrival { uint64_t at; int to; ring::Packet p; int dbm; };
  std::vector<Radio> radios;
  std::vector<Flight> air;
  std::vector<Waiting> waiting;
  std::vector<Arrival> inbox;
  Random random;
  float loss = 0.005f;
  bool polite = false;       // wait while another packet can be heard, as real radios try to
  float busy = 0;            // chance per received packet that this chip then stalls for up to 20 ms
  const Point *person = nullptr;
  bool (*reach)(int a, int b) = nullptr;  // who can hear whom; everyone if not set
  uint32_t sent = 0, collided = 0;

  explicit Room(uint32_t seed) : random{seed} {}
  Room(int nodes, uint32_t seed) : random{seed} { add_ring(nodes, 1); }
  void add_ring(int nodes, uint8_t ring) { for (int i = 0; i < nodes; i++) add(i, nodes, ring); }
  // Every board has its own clock: a different start and up to 40 ppm of drift.
  void add(int id, int nodes, uint8_t ring) {
    uint32_t mac = random.next() >> 8, boot = random.next();
    double drift = 1 + (random.unit() - 0.5) * 80e-6;
    radios.push_back({ring::Node(id, nodes, ring, mac, (uint16_t)random.next()), id, ring, mac, boot, drift, true, 0});
  }
  uint32_t clock(int i, uint64_t us) const { return radios[i].boot + (uint32_t)(uint64_t)(us * radios[i].drift); }
  void restart(int i, int nodes) {
    Radio &r = radios[i];
    r.node = ring::Node(r.id, nodes, r.ring, r.mac, (uint16_t)random.next());
    r.on = true;
  }
  void restart(int i) { restart(i, (int)radios.size()); }
  bool hears(int a, int b) const { return a != b && radios[a].on && radios[b].on && (!reach || reach(a, b)); }

  // Moves time on to `us`. Calls `heard(tx, rx, dbm)` for what radio 0 would print,
  // and `all(radio, tx, rx, dbm)` for what every radio knows.
  template <class F> void step(uint64_t us, F heard) {
    step_all(us, [&](int i, int tx, int rx, int dbm) { if (i == 0) heard(tx, rx, dbm); });
  }
  template <class F> void step_all(uint64_t us, F heard) {
    int n = (int)radios.size();
    for (auto f = air.begin(); f != air.end();) {
      if (us - f->start < ring::AIRTIME_US) { ++f; continue; }
      Flight done = *f;
      f = air.erase(f);
      for (int i = 0; i < n; i++) {
        if (!hears(done.from, i)) continue;
        if (done.spoiled >> i & 1) { collided++; continue; }
        if (random.unit() < loss) continue;
        int dbm = (int)lroundf(strength(NODES[done.from % 12], NODES[i % 12], person, random));
        if (radios[i].busy_until > us) inbox.push_back({us, i, done.p, dbm});
        else take(us, i, done.p, dbm, heard);
      }
    }
    for (size_t k = 0; k < inbox.size();) {  // a chip that stalled catches up, oldest first
      if (radios[inbox[k].to].busy_until > us) { k++; continue; }
      Arrival a = inbox[k];
      inbox.erase(inbox.begin() + k);
      if (radios[a.to].on) take(a.at, a.to, a.p, a.dbm, heard);
    }
    for (size_t k = 0; k < waiting.size();) {
      if (!radios[waiting[k].from].on) { waiting.erase(waiting.begin() + k); continue; }
      if (waiting[k].until > us) { k++; continue; }
      if (channel_busy(us, waiting[k].from)) { waiting[k++].until = us + 250 + random.next() % 620; continue; }
      Waiting w = waiting[k];
      waiting.erase(waiting.begin() + k);
      launch(us, w.from, w.p);
    }
    for (int i = 0; i < n; i++) {
      ring::Packet p;
      if (!radios[i].on || radios[i].busy_until > us || !radios[i].node.due(clock(i, us), p)) continue;
      if (polite && channel_busy(us, i)) waiting.push_back({us + 250 + random.next() % 620, i, p});
      else launch(us, i, p);
    }
  }

 private:
  bool channel_busy(uint64_t us, int i) const {
    for (auto &f : air) if (f.from == i || (f.start < us && hears(f.from, i))) return true;
    return false;
  }
  // Two packets at once spoil each other for everyone who can hear both, and a
  // radio that sends hears nothing.
  void launch(uint64_t us, int from, const ring::Packet &p) {
    sent++;
    Flight f{from, us, p, 1ull << from};
    for (auto &o : air) {
      for (int i = 0; i < (int)radios.size(); i++) {
        bool a = i == o.from || hears(o.from, i), b = i == from || hears(from, i);
        if (a && b) o.spoiled |= 1ull << i, f.spoiled |= 1ull << i;
      }
    }
    air.push_back(f);
  }
  template <class F> void take(uint64_t at, int i, const ring::Packet &p, int dbm, F heard) {
    ring::Reading out[ring::MAX_NODES + 1];
    // A chip notices a packet up to 0.3 ms late.
    int k = radios[i].node.received(clock(i, at) + random.next() % 300, (const uint8_t *)&p, sizeof p, dbm, out);
    for (int j = 0; j < k; j++) heard(i, out[j].tx, out[j].rx, out[j].dbm);
    if (busy > 0 && random.unit() < busy) radios[i].busy_until = at + random.next() % 20000;
  }
};

}  // namespace sim
