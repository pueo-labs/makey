// g++ -std=c++17 -O2 -Wall -Wextra -o ring_test ring_test.cpp && ./ring_test [recording.csv truth.csv]
#include <cstdio>
#include <cstdlib>
#include <map>
#include <vector>
#include "../src/room_sim.h"

static int failures = 0;
static void expect(bool ok, const char *what) {
  printf("%s %s\n", ok ? "ok  " : "FAIL", what);
  failures += !ok;
}

constexpr int N = 12;
constexpr uint64_t S = 1000000, STEP = 500;
using Links = std::map<std::pair<int, int>, int>;

// Runs from a to b and counts the readings of every link.
static Links run(sim::Room &room, uint64_t a, uint64_t b) {
  Links seen;
  for (uint64_t t = a; t < b; t += STEP) room.step(t, [&](int tx, int rx, int) { seen[{tx, rx}]++; });
  return seen;
}

static double worst(const Links &seen, int nodes, double seconds) {
  double low = 1;
  for (int tx = 0; tx < nodes; tx++)
    for (int rx = 0; rx < nodes; rx++) {
      if (tx == rx) continue;
      auto f = seen.find({tx, rx});
      double share = (f == seen.end() ? 0 : f->second) / (seconds / 0.12);
      if (share < low) low = share;
    }
  return low;
}

// Rooms where not everyone hears everyone. `a` and `b` count radios.
static bool line_up(int a, int b) { return abs(a - b) == 1; }                      // 0-1-2-...-11
static bool line_down(int a, int b) { return abs(a - b) == 1 ? a && b : a + b == 11 && !(a && b); }  // 0-11-10-...-1
static bool grid[64][64];
static bool by_grid(int a, int b) { return grid[a][b]; }

static bool all_follow(const sim::Room &room) {
  for (auto &r : room.radios) if (r.on && (!r.node.synced() || r.node.boot() != room.radios[0].node.boot())) return false;
  return true;
}
static bool none_doubled(const sim::Room &room) {
  for (auto &r : room.radios) if (r.on && (r.node.doubled() || r.node.mismatch())) return false;
  return true;
}

// Watches that no radio ever goes back to an earlier start of node 0.
struct Order {
  std::map<uint16_t, int> nth;
  std::vector<int> at;
  bool kept = true;
  void look(const sim::Room &room) {
    nth.insert({room.radios[0].node.boot(), (int)nth.size()});
    at.resize(room.radios.size(), 0);
    for (size_t i = 0; i < room.radios.size(); i++) {
      auto &n = room.radios[i].node;
      auto f = nth.find(n.boot());
      if (!room.radios[i].on || !n.synced() || f == nth.end()) continue;
      kept &= f->second >= at[i];
      at[i] = f->second;
    }
  }
};

// Runs until every radio follows node 0, and returns how long that took.
static double settle(sim::Room &room, uint64_t &t, uint64_t most, Order *order = nullptr) {
  uint64_t a = t;
  for (; t < a + most; t += STEP) {
    room.step(t, [](int, int, int) {});
    if (order) order->look(room);
    if (all_follow(room)) break;
  }
  return (t - a) / 1e6;
}

static void restarts() {
  {  // the cycle number passes 65535 and starts again at 0
    sim::Room room(3, 11);
    room.reach = line_up;
    uint64_t t = 0;
    bool always = true;
    int wrapped = 0;
    uint16_t last = 0;
    settle(room, t, 2 * S);
    for (uint64_t end = 2100 * S; t < end; t += STEP) {
      room.step(t, [](int, int, int) {});
      always &= all_follow(room);
      uint16_t c = room.radios[2].node.cycle();
      wrapped += c < last;
      last = c;
    }
    expect(always && wrapped == 1, "a node that hears only relays stays in step for 70,000 cycles, past the largest cycle number");
    room.restart(0);
    double took = settle(room, t, 20 * S);
    printf("     after 35 minutes and a restart of node 0, all follow again in %.2f s\n", took);
    expect(took < 1, "after a long run and a restart of node 0, a node that hears only relays follows at once");
  }
  for (float loss : {0.0f, 0.1f, 0.3f}) {
    double slowest = 0;
    bool kept = true;
    for (uint32_t seed = 1; seed <= 40; seed++) {
      sim::Room room(N, seed * 104729);
      room.reach = seed % 2 ? line_up : line_down;
      room.loss = loss;
      room.polite = seed % 4 < 2;
      uint64_t t = 0;
      Order order;
      settle(room, t, 30 * S, &order);
      for (int k = room.random.next() % 4; k >= 0; k--) {  // up to four restarts, some before the last one has spread
        uint64_t end = t + room.random.next() % (2 * S);
        for (; t < end; t += STEP) { room.step(t, [](int, int, int) {}); order.look(room); }
        room.restart(0);
      }
      double took = settle(room, t, 60 * S, &order);
      if (took > slowest) slowest = took;
      for (uint64_t end = t + 3 * S; t < end; t += STEP) { room.step(t, [](int, int, int) {}); order.look(room); }
      kept &= order.kept && none_doubled(room);
    }
    printf("     chains of 12, %2.0f%% loss, node 0 restarts 1 to 4 times: slowest to follow %.1f s\n", loss * 100, slowest);
    expect(kept, "no node goes back to an earlier start of node 0, and nobody reports a double");
    expect(slowest < 20, "every node follows the last start");
  }
}

// Random rooms, clocks, losses, stalls and restarts of anyone.
static void random_rooms() {
  const int seeds = 300;
  int followed = 0, calm = 0, kept = 0;
  double slowest = 0;
  for (uint32_t seed = 1; seed <= seeds; seed++) {
    sim::Random r{seed * 2654435761u | 1};
    int nodes = 3 + r.next() % 10;
    sim::Room room(0, r.next() | 1);
    for (int i = 0; i < nodes; i++) room.add(i, nodes, 1);
    memset(grid, 0, sizeof grid);
    for (int i = 1; i < nodes; i++) { int j = r.next() % i; grid[i][j] = grid[j][i] = true; }
    for (int k = r.next() % (nodes * nodes); k > 0; k--) { int i = r.next() % nodes, j = r.next() % nodes; grid[i][j] = grid[j][i] = i != j; }
    room.reach = by_grid;
    room.loss = 0.3f * r.unit();
    room.polite = r.next() % 2;
    room.busy = r.next() % 2 ? 0.01f : 0;
    for (auto &n : room.radios) n.on = r.next() % 3;  // the rest start later, in any order
    uint64_t t = 0;
    Order order;
    for (uint64_t end = (3 + r.next() % 6) * S; t < end; t += STEP) {
      if (r.next() % 2000 == 0) {
        int i = r.next() % nodes;
        if ((int)order.at.size() > i) order.at[i] = 0;  // it knows nothing any more, so old news may reach it first
        if (r.next() % 2) room.restart(i, nodes); else room.radios[i].on = false;
      }
      room.step(t, [](int, int, int) {});
      order.look(room);
    }
    for (int i = 0; i < nodes; i++) if (!room.radios[i].on) { room.restart(i, nodes); order.at[i] = 0; }
    double took = settle(room, t, 30 * S, &order);
    if (took > slowest) slowest = took;
    followed += all_follow(room);
    kept += order.kept;
    calm += none_doubled(room);
  }
  printf("     %d random rooms: slowest to follow %.1f s\n", seeds, slowest);
  expect(followed == seeds, "random rooms with lost packets, stalls and restarts of anyone all find back into step");
  expect(kept == seeds && calm == seeds, "without going back in time or false reports of doubles");
}

static void two_rings() {
  for (bool polite : {false, true}) {
    // 80 ppm apart, the most their clocks allow: the slots pass each other completely in 125 s.
    sim::Room room(77);
    room.add_ring(N, 1);
    room.add_ring(N, 2);
    room.polite = polite;
    for (int i = 0; i < 2 * N; i++) room.radios[i].drift = i < N ? 1 - 40e-6 : 1 + 40e-6;
    double low = 1, sum = 0;
    const int parts = 26;
    for (int k = 0; k <= parts; k++) {
      double total = 0;
      for (uint64_t t = 5 * k * S; t < 5 * (k + 1) * S; t += 100) room.step(t, [&](int, int, int) { total++; });
      if (k == 0) continue;  // still starting
      double share = total / (N * (N - 1) * 5 / 0.12);
      sum += share;
      if (share < low) low = share;
    }
    bool separate = true;
    for (int i = 0; i < 2 * N; i++) separate &= room.radios[i].node.synced() && room.radios[i].node.boot() == room.radios[i < N ? 0 : N].node.boot();
    printf("     two rings drift past each other for 130 s, radios %s: %.0f%% of readings arrive, %.0f%% in the worst 5 s\n",
           polite ? "wait their turn" : "do not wait", sum / parts * 100, low * 100);
    expect(separate && none_doubled(room), "two rings with different RING numbers never mix");
    expect(low > (polite ? 0.9 : 0.4), "and neither silences the other");
  }
  bool told = true;
  for (uint32_t seed = 1; seed <= 20; seed++) {
    sim::Room room(seed * 31337);
    room.add_ring(N, 1);
    room.add_ring(N, 1);  // nobody changed RING
    room.polite = seed % 2;
    run(room, 0, 15 * S);
    told &= __builtin_popcount(room.radios[0].node.doubled()) > 2 && __builtin_popcount(room.radios[N].node.doubled()) > 2;
  }
  expect(told, "two rings with the same RING number: both node 0s report it within 15 s");
}

static void twins() {
  for (float loss : {0.0f, 0.3f}) {
    int found = 0, wrong = 0, runs = 0, cleared = 0;
    double slowest = 0;
    for (uint32_t seed = 1; seed <= 60; seed++) {
      for (bool chain : {false, true}) {
        sim::Room room(N, seed * 7907 + chain);
        int id = seed % N;
        room.add(id, N, 1);
        room.radios[N].drift = seed % 3 ? room.radios[N].drift : room.radios[id].drift;  // some never drift apart
        memset(grid, 0, sizeof grid);
        for (int i = 0; i < N; i++) for (int j = 0; j < N; j++) grid[i][j] = chain ? line_up(i, j) : i != j;
        // The double never hears its twin. In the chain it sits beside the far end.
        for (int i = 0; i < N; i++) grid[i][N] = grid[N][i] = i != id && (!chain || i >= N - 2);
        if (chain && id >= N - 2) grid[id][N] = grid[N][id] = true;
        room.reach = by_grid;
        room.loss = loss;
        room.polite = seed % 2;
        runs++;
        uint64_t t = 0;
        for (; t < 40 * S && !(room.radios[0].node.doubled() >> id & 1); t += STEP) room.step(t, [](int, int, int) {});
        found += room.radios[0].node.doubled() >> id & 1;
        wrong += (room.radios[0].node.doubled() & ~(1u << id)) != 0;
        if (t / 1e6 > slowest) slowest = t / 1e6;
        room.radios[N].on = false;  // the person unplugs it
        uint64_t end = t + 30 * S;
        for (; t < end && !(none_doubled(room) && all_follow(room)); t += STEP) room.step(t, [](int, int, int) {});
        cleared += t < end;
      }
    }
    printf("     two boards with one number, %2.0f%% loss: node 0 knew in %d of %d rooms, at the latest after %.1f s\n", loss * 100, found, runs, slowest);
    expect(found == runs && wrong == 0, "node 0 reports a number that two boards share, its own too, even through a chain");
    expect(cleared == runs, "and the report ends after one is unplugged");
  }
  int calm = 0;
  for (uint32_t seed = 1; seed <= 30; seed++) {  // a new board takes the place of a broken one
    sim::Room room(N, seed * 6007);
    room.reach = line_up;
    room.loss = 0.2f;
    int id = seed % (N - 1);
    run(room, 0, 5 * S);
    room.radios[id].on = false;
    uint64_t t = 5 * S + room.random.next() % (3 * S) + 2 * S;  // swapping takes a person at least 2 s
    bool quiet = true;
    for (uint64_t u = 5 * S; u < 20 * S; u += STEP) {
      if (u >= t) {
        t = 1000 * S;
        room.radios[id].mac = room.random.next() >> 8;
        room.restart(id);
      }
      room.step(u, [](int, int, int) {});
      quiet &= none_doubled(room);
    }
    calm += quiet;
  }
  expect(calm == 30, "a board that replaces another with the same number is no double");
}

static void timing() {
  bool good = true;
  double low = 1;
  for (uint32_t seed = 1; seed <= 10; seed++) {
    sim::Room room(N, seed * 99991);
    room.busy = 0.01f;  // each chip stalls for up to 20 ms, about once a second
    room.polite = true;
    run(room, 0, 2 * S);
    Links l = run(room, 2 * S, 32 * S);
    double total = 0;
    for (auto &kv : l) total += kv.second;
    double share = total / (N * (N - 1) * 30 / 0.12);
    if (share < low) low = share;
    good &= all_follow(room);
  }
  printf("     chips that stall for up to 20 ms once a second: %.1f%% of readings arrive\n", low * 100);
  expect(good && low > 0.85, "a busy chip loses a few readings, not the ring");

  ring::Node n(0, N, 1, 1, 1);
  ring::Packet p;
  uint32_t t = 0xFFFFF000u;  // just before the microsecond clock starts again at 0
  int turns = 0;
  for (int i = 0; i < 12000; i++, t += 1000) turns += n.due(t, p);
  expect(turns == 100, "the microsecond clock may start again at 0");
  t += 1000 * S;  // stopped for 17 minutes
  bool sane = true;
  for (int i = 0; i < 1200; i++, t += 1000) if (n.due(t, p)) sane &= p.into_us <= ring::LAST_START_US;
  expect(sane, "nor does a long stop confuse node 0");
}

static ring::Packet packet(int from, uint16_t boot, uint16_t cycle, uint8_t age = 0) {
  return ring::Packet{{'S', 'R'}, ring::VERSION, 1, N, (uint8_t)from, {7, 7, (uint8_t)from}, boot, cycle, age, 0, 0, 0, {}, {}};
}
static int give(ring::Node &n, uint32_t t, const ring::Packet &p, int dbm, ring::Reading *out) {
  return n.received(t, (const uint8_t *)&p, sizeof p, dbm, out);
}

static void readings() {
  ring::Reading out[ring::MAX_NODES + 1];
  {
    ring::Node n(3, N, 1, 1, 1);
    expect(give(n, 0, packet(0, 5, 1), 0, out) == 0 && give(n, 0, packet(0, 5, 2), 31, out) == 0 &&
           give(n, 0, packet(0, 5, 3), -128, out) == 0 && n.synced(), "a strength of 0 or more, or below -120, is no reading, but still tells the time");
    ring::Packet p = packet(0, 5, 4);
    for (int i = 0; i < ring::MAX_NODES; i++) p.heard[i] = (int8_t)(i == 2 ? 0 : i == 4 ? 5 : i == 5 ? -128 : i == 6 ? -121 : -60);
    expect(give(n, 0, p, -50, out) == 1 + (N - 1) - 4, "the same for what others heard, and for numbers the ring does not have");
  }
  {  // 7 stops hearing 2, while 2 still hears 7
    sim::Room room(N, 8);
    for (int i = 0; i < N; i++) for (int j = 0; j < N; j++) grid[i][j] = i != j;
    room.reach = by_grid;
    run(room, 0, 3 * S);
    grid[2][7] = false;
    run(room, 3 * S, 3 * S + 260000);
    Links l = run(room, 3 * S + 260000, 8 * S);
    expect(l.count({2, 7}) == 0 && l[{7, 2}] > 35, "a direction that fades out is gone within two cycles; the other one stays");
  }
  {  // hears one packet, is alone for an hour, and comes back
    ring::Node n(5, N, 1, 1, 1);
    ring::Packet p;
    give(n, 0, packet(0, 5, 1), -50, out);
    give(n, 100, packet(4, 5, 1), -44, out);
    uint32_t t = 200;
    while (n.due(t, p) || n.synced()) t += 1000;
    t += 1000 * S;
    give(n, t, packet(0, 9, 1), -61, out);
    while (!n.due(t, p)) t += 100;
    expect(p.heard[0] == -61 && p.heard[4] == 0, "a node that returns does not repeat what it heard before");
  }
  {
    int n = 0;
    ring::Packet p;
    for (int id : {-1, N, 255, -2147483647}) {
      ring::Node bad(id, N, 1, 1, 1);
      for (uint32_t t = 0; t < S; t += 1000) n += bad.due(t, p) + give(bad, t, packet(0, 5, t / 1000), -50, out);
    }
    for (int nodes : {0, -1, ring::MAX_NODES + 1}) {
      ring::Node bad(0, nodes, 1, 1, 1);
      for (uint32_t t = 0; t < S; t += 1000) n += bad.due(t, p) + give(bad, t, packet(0, 5, 1), -50, out);
    }
    expect(n == 0, "a board without a number, or with one the ring does not have, stays silent");
  }
}

static void hostile() {
  ring::Reading out[ring::MAX_NODES + 1];
  sim::Random r{99};
  int accepted = 0;
  {
    ring::Node n(3, N, 1, 1, 1);
    uint8_t junk[300];
    for (int i = 0; i < 100000; i++) {
      for (auto &b : junk) b = (uint8_t)r.next();
      accepted += n.received(i, junk, r.next() % 300, -50, out);
    }
    expect(accepted == 0 && !n.synced(), "100,000 packets of noise are ignored");
    ring::Packet p = packet(0, 5, 1);
    p.ring = 2;
    expect(give(n, 1, p, -50, out) == 0 && !n.mismatch(), "a neighbour's ring is ignored");
    p = packet(0, 5, 1);
    p.nodes = 8;
    expect(give(n, 1, p, -50, out) == 0 && n.mismatch(), "a board made for a ring of another size is ignored and reported");
    ring::Node m(3, N, 1, 1, 1);
    uint8_t old[29] = {'S', 'R', 1, N, 0, 9};
    expect(m.received(1, old, sizeof old, -50, out) == 0 && m.mismatch() && !m.synced(), "so is a board with the first version of the program");
  }
  {
    bool rejected = true;
    for (int k = 0; k < 4; k++) {
      ring::Node n(3, N, 1, 1, 1);
      ring::Packet p = packet(1, 5, 1);
      if (k == 0) p.from = N;
      if (k == 1) p.into_us = ring::LAST_START_US + 1;
      if (k == 2) p.age = ring::MAX_AGE + 1;
      if (k == 3) p.from = 0, p.age = 1;
      rejected &= give(n, 1, p, -50, out) == 0 && !n.synced();
    }
    expect(rejected, "packets with impossible values are ignored");
  }
  {  // everything right except the contents
    bool good = true;
    for (int id : {0, 3}) {
      ring::Node n(id, N, 1, 1, 1);
      uint32_t t = 0;
      for (int i = 0; i < 300000; i++) {
        ring::Packet p, o;
        for (size_t k = 0; k < sizeof p; k++) ((uint8_t *)&p)[k] = (uint8_t)r.next();
        memcpy(&p, "SR", 2);
        p.version = ring::VERSION, p.ring = 1, p.nodes = N;
        if (i % 2) p.from %= N, p.into_us %= 7500, p.age %= p.from ? 61 : 1;
        int k = give(n, t += r.next() % 3000, p, (int)(r.next() % 300) - 200, out);
        good &= k >= 0 && k <= N;
        for (int j = 0; j < k; j++) good &= out[j].tx < N && out[j].rx < N && out[j].tx != out[j].rx && ring::real(out[j].dbm);
        if (n.due(t, o)) good &= o.from == id && o.into_us <= ring::LAST_START_US && o.age <= ring::MAX_AGE;
      }
      if (id) {  // and then it stops
        ring::Packet o;
        for (int i = 0; i < 8000; i++) n.due(t += 1000, o);
        good &= !n.synced();
      }
    }
    expect(good, "600,000 forged packets never give an impossible reading or break a node for good");
  }
}

int main(int argc, char **argv) {
  {
    bool all = true, clean = true;
    for (uint32_t seed = 1; seed <= 20; seed++) {
      sim::Room room(N, seed * 7919);
      room.loss = 0;
      run(room, 0, 2 * S);
      room.collided = 0;
      Links l = run(room, 2 * S, 32 * S);
      all &= worst(l, N, 30) > 0.99;
      clean &= room.collided == 0;
    }
    expect(all, "20 rings with random clocks: every one of 132 directed links arrives every cycle");
    expect(clean, "no two nodes ever send at once");
  }
  {
    sim::Room room(N, 42);
    room.loss = 0.005f;
    run(room, 0, 2 * S);
    expect(worst(run(room, 2 * S, 302 * S), N, 300) > 0.98, "with 0.5% of packets lost, every link still delivers over 98% for 5 minutes");
  }
  {
    sim::Room room(N, 5);
    run(room, 0, 3 * S);
    room.radios[4].on = false;
    run(room, 3 * S, 4 * S);
    Links l = run(room, 4 * S, 14 * S);
    bool dead = true, rest = true;
    for (auto &kv : l) dead &= kv.first.first != 4 && kv.first.second != 4;
    for (int i = 0; i < N; i++) for (int j = 0; j < N; j++) if (i != j && i != 4 && j != 4) rest &= l[{i, j}] > 75;
    expect(dead, "a node that loses power leaves no stale readings");
    expect(rest, "the other links carry on");
    room.restart(4);
    run(room, 14 * S, 15 * S);
    expect(run(room, 15 * S, 25 * S)[{4, 9}] > 75, "it rejoins within a second");
  }
  {
    sim::Room room(N, 6);
    run(room, 0, 3 * S);
    room.radios[0].on = false;
    run(room, 3 * S, 11 * S);  // the last news of node 0 dies after 60 cycles
    uint32_t before = room.sent;
    run(room, 11 * S, 30 * S);
    expect(room.sent == before, "without node 0 the ring falls silent, and stays so");
    room.restart(0);
    run(room, 30 * S, 31 * S);
    room.collided = 0;
    expect(worst(run(room, 31 * S, 41 * S), N, 10) > 0.9 && room.collided == 0, "it recovers when node 0 restarts");
    room.restart(0);  // so quickly that the others never noticed
    run(room, 41 * S, 49 * S);
    room.collided = 0;
    expect(worst(run(room, 49 * S, 59 * S), N, 10) > 0.9 && room.collided == 0, "and when node 0 restarts in an instant");
  }
  restarts();
  random_rooms();
  two_rings();
  twins();
  timing();
  readings();
  hostile();
  if (argc == 3) {  // 20 s of an empty room, then someone stands at three places
    FILE *csv = fopen(argv[1], "w"), *truth = fopen(argv[2], "w");
    if (!csv || !truth) return 2;
    fprintf(csv, "ts_ms,tx_id,rx_id,rssi_dbm\n");
    fprintf(truth, "ts_ms,x_m,y_m\n");
    const sim::Point stops[] = {{-1.2f, 0.9f}, {0.6f, -0.8f}, {1.5f, 1.2f}};
    sim::Room room(N, 2027);
    for (uint64_t t = 0; t < 50 * S; t += STEP) {
      if (t >= 20 * S) room.person = &stops[(t - 20 * S) / (10 * S)];
      // Warnings for people must not disturb SeeFi.
      if (t % (10 * S) == 0) fprintf(csv, "# WARNING: two boards are number 4, so its readings are left out. Give one another number\n");
      // Leave out the first 2 s after each move, while SeeFi averages.
      if (room.person && t % (500000) == 0 && (t / S) % 10 >= 2) fprintf(truth, "%llu,%.2f,%.2f\n", (unsigned long long)t / 1000, room.person->x, room.person->y);
      room.step(t, [&](int tx, int rx, int dbm) { fprintf(csv, "%llu,%d,%d,%d\n", (unsigned long long)t / 1000, tx, rx, dbm); });
    }
    fclose(csv);
    fclose(truth);
  }
  return failures != 0;
}
