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
  struct Flight { int from; uint32_t at; ring::Packet p; bool spoiled; };
  struct Radio { ring::Node node; uint32_t boot; double drift; bool on; };
  std::vector<Radio> radios;
  std::vector<Flight> air;
  Random random;
  float loss = 0.005f;
  const Point *person = nullptr;
  uint32_t sent = 0, collided = 0;

  Room(int nodes, uint32_t seed) : random{seed} {
    for (int i = 0; i < nodes; i++) {
      // Every board has its own clock: a different start and up to 40 ppm of drift.
      radios.push_back({ring::Node(i, nodes), random.next(), 1 + (random.unit() - 0.5) * 80e-6, true});
    }
  }
  uint32_t clock(int i, uint64_t us) const { return radios[i].boot + (uint32_t)(uint64_t)(us * radios[i].drift); }
  void restart(int i) { radios[i].node = ring::Node(i, (int)radios.size()); radios[i].on = true; }

  // Moves time on to `us`. Calls `heard(tx, rx, dbm)` for what node 0 would print.
  template <class F> void step(uint64_t us, F heard) {
    int n = (int)radios.size();
    for (auto f = air.begin(); f != air.end();) {
      if ((int32_t)((uint32_t)us - f->at) < (int32_t)ring::AIRTIME_US) { ++f; continue; }
      Flight done = *f;
      f = air.erase(f);
      if (done.spoiled) { collided++; continue; }
      for (int i = 0; i < n; i++) {
        if (i == done.from || !radios[i].on || random.unit() < loss) continue;
        float dbm = strength(NODES[done.from], NODES[i], person, random);
        ring::Reading out[ring::MAX_NODES + 1];
        // A busy chip notices a packet up to 0.3 ms late.
        uint32_t noticed = clock(i, us) + random.next() % 300;
        int k = radios[i].node.received(noticed, (const uint8_t *)&done.p, sizeof done.p, lroundf(dbm), out);
        if (i == 0) for (int j = 0; j < k; j++) heard(out[j].tx, out[j].rx, out[j].dbm);
      }
    }
    for (int i = 0; i < n; i++) {
      ring::Packet p;
      if (!radios[i].on || !radios[i].node.due(clock(i, us), p)) continue;
      sent++;
      Flight f{i, (uint32_t)us, p, false};
      for (auto &o : air) o.spoiled = f.spoiled = true;
      air.push_back(f);
    }
  }
};

}  // namespace sim
