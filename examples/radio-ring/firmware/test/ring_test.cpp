// g++ -std=c++17 -O2 -Wall -Wextra -o ring_test ring_test.cpp && ./ring_test [recording.csv truth.csv]
#include <cstdio>
#include <cstdlib>
#include <map>
#include "../src/room_sim.h"

static int failures = 0;
static void expect(bool ok, const char *what) {
  printf("%s %s\n", ok ? "ok  " : "FAIL", what);
  failures += !ok;
}

constexpr uint64_t S = 1000000, STEP = 250;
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

int main(int argc, char **argv) {
  const int N = 12;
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
    run(room, 3 * S, 6 * S);
    uint32_t before = room.sent;
    run(room, 6 * S, 16 * S);
    expect(room.sent == before, "without node 0 the ring falls silent");
    room.restart(0);
    run(room, 16 * S, 17 * S);
    room.collided = 0;
    expect(worst(run(room, 17 * S, 27 * S), N, 10) > 0.9 && room.collided == 0, "it recovers when node 0 restarts");
    room.restart(0);  // so quickly that the others never noticed
    run(room, 27 * S, 28 * S);
    room.collided = 0;
    expect(worst(run(room, 28 * S, 38 * S), N, 10) > 0.9 && room.collided == 0, "and when node 0 restarts in an instant");
  }
  {
    ring::Node a(3, N);
    ring::Reading out[ring::MAX_NODES + 1];
    ring::Packet p{{'S', 'R'}, 1, N, 0, 9, {}};
    uint8_t junk[sizeof p];
    sim::Random r{99};
    int accepted = 0;
    for (int i = 0; i < 100000; i++) {
      for (auto &b : junk) b = (uint8_t)r.next();
      accepted += a.received(i, junk, r.next() % 64, -50, out);
    }
    expect(accepted == 0, "100,000 packets of noise are ignored");
    p.nodes = 8;
    expect(a.received(1, (uint8_t *)&p, sizeof p, -50, out) == 0, "a neighbour's ring of another size is ignored");
    p.nodes = N;
    p.from = 3;
    expect(a.received(1, (uint8_t *)&p, sizeof p, -50, out) == 0 && a.twins == 1, "a second board with the same number is noticed");
    p.from = 0;
    memset(p.heard, -60, sizeof p.heard);
    expect(a.received(0xFFFFFFF0u, (uint8_t *)&p, sizeof p, 20, out) == N && out[0].dbm == -1, "a full packet gives one reading per node, always below 0 dBm");
  }
  if (argc == 3) {  // 20 s of an empty room, then someone stands at three places
    FILE *csv = fopen(argv[1], "w"), *truth = fopen(argv[2], "w");
    if (!csv || !truth) return 2;
    fprintf(csv, "ts_ms,tx_id,rx_id,rssi_dbm\n");
    fprintf(truth, "ts_ms,x_m,y_m\n");
    const sim::Point stops[] = {{-1.2f, 0.9f}, {0.6f, -0.8f}, {1.5f, 1.2f}};
    sim::Room room(N, 2027);
    for (uint64_t t = 0; t < 50 * S; t += STEP) {
      if (t >= 20 * S) room.person = &stops[(t - 20 * S) / (10 * S)];
      // Leave out the first 2 s after each move, while SeeFi averages.
      if (room.person && t % (500000) == 0 && (t / S) % 10 >= 2) fprintf(truth, "%llu,%.2f,%.2f\n", (unsigned long long)t / 1000, room.person->x, room.person->y);
      room.step(t, [&](int tx, int rx, int dbm) { fprintf(csv, "%llu,%d,%d,%d\n", (unsigned long long)t / 1000, tx, rx, dbm); });
    }
    fclose(csv);
    fclose(truth);
  }
  return failures != 0;
}
