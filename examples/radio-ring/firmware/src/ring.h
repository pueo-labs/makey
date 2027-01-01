// The radio ring: who sends when, and who heard whom how loudly.
// Plain C++ with no Arduino in it, so the same code runs on the chip, in the
// emulator and in test/ring_test.cpp.
//
// Time is cut into cycles of one slot per node. Node 0 starts each cycle and is
// the clock for everyone. A packet says which cycle it knows of, how old that
// news is and how far into its slot it was sent. So a node that hears any packet
// knows when the cycle began, and passes the time on to nodes that cannot hear
// node 0. News older than MAX_AGE cycles is dead: without node 0 the ring falls
// silent, whatever the nodes still tell each other.
//
// Every node sends at a random moment in its slot. Two rings that drift past
// each other then lose some packets now and then, not all of them for minutes.
#pragma once
#include <stdint.h>
#include <string.h>

namespace ring {

constexpr int MAX_NODES = 20;
constexpr uint32_t SLOT_US = 10000;        // 12 nodes: a 120 ms cycle, which SeeFi expects
constexpr uint32_t SPREAD_US = 5000;       // a node starts this much into its slot at most,
constexpr uint32_t LAST_START_US = 7500;   // or this much if its chip was busy; later it skips a turn
constexpr int MAX_AGE = 60;                // cycles; news crosses 19 hops in far fewer
constexpr uint8_t VERSION = 2;             // change it whenever Packet changes

#pragma pack(push, 1)
struct Board {
  uint8_t number;
  uint8_t age;               // cycles since it sent
  uint8_t mac[3];            // the end of its address; all 0 = this entry is empty
};
struct Packet {
  uint8_t magic[2];          // 'S', 'R'
  uint8_t version;
  uint8_t ring;              // packets of another ring are ignored
  uint8_t nodes;
  uint8_t from;
  uint8_t mac[3];            // the end of the sender's address: tells two boards with one number apart
  uint16_t boot;             // random, new each time node 0 starts
  uint16_t cycle;            // the newest cycle heard of from node 0
  uint8_t age;               // cycles since then; always 0 from node 0
  uint16_t into_us;          // sent this long after the slot began
  uint8_t doubled;           // a number that two boards share
  uint8_t doubled_left;      // cycles until that is forgotten, 0 = nothing to report
  Board boards[2];           // who else is there, a few at a time, for nodes that cannot hear them
  int8_t heard[MAX_NODES];   // dBm since this node's last turn, 0 = nothing
};
#pragma pack(pop)

// From sent to received: 1 Mbit/s, with 192 us of preamble and 43 bytes of Wi-Fi around ours.
constexpr uint32_t AIRTIME_US = 192 + 8 * (43 + sizeof(Packet));
static_assert(LAST_START_US + AIRTIME_US + 1000 < SLOT_US, "a packet must end well inside its slot");

struct Reading {
  uint8_t tx, rx;
  int8_t dbm;
};

// How much later a is than b, with a clock that wraps around.
inline int32_t later(uint32_t a, uint32_t b) { return (int32_t)(a - b); }

// SeeFi takes -120 and up. The radio says 0 or more when it has no real value.
inline bool real(int dbm) { return dbm >= -120 && dbm < 0; }

class Node {
 public:
  // `mac` is the last three bytes of this board's address, `boot` any random number.
  Node(int id, int nodes, uint8_t ring, uint32_t mac, uint16_t boot)
      : ok_(nodes >= 2 && nodes <= MAX_NODES && id >= 0 && id < nodes),
        id_(id), nodes_(nodes), ring_(ring), mac_(mac & 0xFFFFFF), boot_(boot), dice_((mac << 8) ^ boot ^ 0x5EEF1u) {
    if (dice_ == 0) dice_ = 1;
  }

  // Call often with a microsecond clock. True when `out` must be sent now.
  bool due(uint32_t now, Packet &out) {
    if (!ok_) return false;
    if (id_ == 0 && !synced_) {
      synced_ = true;
      start_ = now;
      new_turn();
    }
    pass_time(now);
    int32_t into = later(now, start_ + id_ * SLOT_US);
    if (!synced_ || sent_ || into < (int32_t)wait_) return false;
    sent_ = true;
    out = Packet{{'S', 'R'}, VERSION, ring_, (uint8_t)nodes_, (uint8_t)id_,
                 {(uint8_t)(mac_ >> 16), (uint8_t)(mac_ >> 8), (uint8_t)mac_},
                 boot_, cycle_, age_, (uint16_t)into, 0, 0, {}, {}};
    for (int i = 0; i < nodes_ && !out.doubled_left; i++) {  // take turns if there are several
      tell_ = (tell_ + 1) % nodes_;
      out.doubled = (uint8_t)tell_;
      out.doubled_left = doubled_[tell_];
    }
    for (Board &b : out.boards) next_board(b);
    memcpy(out.heard, heard_, sizeof heard_);
    memset(heard_, 0, sizeof heard_);
    return into <= (int32_t)LAST_START_US;  // too late: it would reach into the next slot
  }

  // Call for every packet received, with the time it came in. Returns how many
  // readings went into `out`, which needs room for MAX_NODES + 1.
  int received(uint32_t now, const uint8_t *data, int length, int dbm, Reading *out) {
    Packet p;
    if (!ok_ || length < 3 || data[0] != 'S' || data[1] != 'R') return 0;
    if (data[2] != VERSION) mismatch_ = MAX_AGE;
    if (data[2] != VERSION || length != (int)sizeof p) return 0;
    memcpy(&p, data, sizeof p);
    if (p.ring != ring_) return 0;
    if (p.nodes != nodes_) {
      mismatch_ = MAX_AGE;
      return 0;
    }
    if (p.from >= nodes_ || p.into_us > LAST_START_US || p.age > (p.from ? MAX_AGE : 0)) return 0;
    pass_time(now);
    check_numbers(p);
    if (p.from == id_) return 0;
    follow(p, now);

    int n = 0;
    if (real(dbm)) {
      heard_[p.from] = (int8_t)dbm;
      add(out, n, p.from, id_, dbm);
    }
    for (int i = 0; i < nodes_; i++) {
      if (i != p.from && real(p.heard[i])) add(out, n, i, p.from, p.heard[i]);
    }
    return n;
  }

  bool synced() const { return synced_; }
  uint16_t boot() const { return boot_; }
  uint16_t cycle() const { return cycle_; }
  uint32_t cycle_us() const { return nodes_ * SLOT_US; }
  // One bit for each number that two boards share.
  uint32_t doubled() const {
    uint32_t bits = 0;
    for (int i = 0; i < nodes_ && ok_; i++) bits |= (uint32_t)(doubled_[i] > 0) << i;
    return bits;
  }
  // A board with another version of this program, or made for another number of nodes, is near.
  bool mismatch() const { return mismatch_ > 0; }

 private:
  void new_turn() {
    sent_ = false;
    dice_ ^= dice_ << 13; dice_ ^= dice_ >> 17; dice_ ^= dice_ << 5;
    wait_ = dice_ % SPREAD_US;
  }

  // Starts new cycles as time goes by, heard from node 0 or not.
  void pass_time(uint32_t now) {
    while (synced_ && later(now, start_ + cycle_us()) >= 0) {
      start_ += cycle_us();
      new_turn();
      if (up_ < 255) up_++;
      if (mismatch_) mismatch_--;
      for (int i = 0; i < nodes_; i++) {
        if (doubled_[i]) doubled_[i]--;
        for (Known &k : known_[i]) {
          if (k.first < 255) k.first++;
          if (k.mac && ++k.last > MAX_AGE) k = Known();
        }
      }
      if (id_ == 0) cycle_++;
      else if (++age_ > MAX_AGE) forget();
    }
  }

  // Out of step. What was heard until now would be stale when the ring returns.
  void forget() {
    synced_ = false;
    memset(heard_, 0, sizeof heard_);
    memset(doubled_, 0, sizeof doubled_);
    for (auto &both : known_) both[0] = both[1] = Known();
  }

  // Takes the time from p if its news left node 0 later than ours did. The order
  // in which things really happened never loops, so nodes cannot flip back to an
  // earlier start of node 0, however long others still talk about it.
  void follow(const Packet &p, uint32_t now) {
    uint32_t start = now - AIRTIME_US - p.from * SLOT_US - p.into_us;
    int32_t newer = later(start - p.age * cycle_us(), start_ - age_ * cycle_us());
    bool same = p.boot == boot_;
    if (id_ == 0) return;
    if (!synced_ || (same ? (int16_t)(p.cycle - cycle_) > 0 : newer > 0)) {
      int32_t jump = later(start, start_), half = (int32_t)cycle_us() / 2;
      if (!synced_ || jump > half || jump < -half) new_turn();
      synced_ = true;
      start_ = start;
      boot_ = p.boot;
      cycle_ = p.cycle;
      age_ = p.age;
    } else if (same && newer < 0 && newer > -(int32_t)SLOT_US) {
      start_ += newer;  // a busy radio or chip only ever makes a packet late, so the earliest is right
    }
  }

  // Notes that the board with this address sent as this number, `age` cycles ago.
  // A board that replaces another starts after the other stopped. If each was
  // heard after the other began, there are two.
  void check_number(int number, const uint8_t *mac_bytes, int age) {
    uint32_t mac = address(mac_bytes);
    if (number >= nodes_ || age > MAX_AGE || !mac) return;
    if (number == id_) {
      if (mac != mac_ && age + 2 < up_) doubled_[id_] = MAX_AGE;
      return;
    }
    Known &a = known_[number][0], &b = known_[number][1];
    Known &k = a.mac == mac ? a : b.mac == mac ? b : !a.mac ? a : !b.mac ? b : a.last > b.last ? a : b;
    if (k.mac != mac) {
      if (k.mac && k.last <= age) return;  // this is older news than both
      k = Known{mac, (uint8_t)age, (uint8_t)age};
    }
    if (age < k.last) k.last = (uint8_t)age;
    if (age > k.first) k.first = (uint8_t)age;
    if (a.mac && b.mac && a.first > b.last + 1 && b.first > a.last + 1) doubled_[number] = MAX_AGE;
  }

  void check_numbers(const Packet &p) {
    check_number(p.from, p.mac, 0);
    for (const Board &b : p.boards) check_number(b.number, b.mac, b.age);
    // One less at each hop, so a rumour always dies out.
    if (p.doubled < nodes_ && p.doubled_left <= MAX_AGE && p.doubled_left > doubled_[p.doubled] + 1) {
      doubled_[p.doubled] = p.doubled_left - 1;
    }
  }

  void next_board(Board &out) {
    for (int i = 0; i < 2 * nodes_; i++) {
      share_ = (share_ + 1) % (2 * nodes_);
      const Known &k = known_[share_ / 2][share_ % 2];
      if (!k.mac) continue;
      out = Board{(uint8_t)(share_ / 2), k.last, {(uint8_t)(k.mac >> 16), (uint8_t)(k.mac >> 8), (uint8_t)k.mac}};
      return;
    }
  }

  // Readings of a number that two boards share come from two places. Better none.
  void add(Reading *out, int &n, int tx, int rx, int dbm) const {
    if (!doubled_[tx] && !doubled_[rx]) out[n++] = {(uint8_t)tx, (uint8_t)rx, (int8_t)dbm};
  }

  static uint32_t address(const uint8_t *m) { return (uint32_t)m[0] << 16 | (uint32_t)m[1] << 8 | m[2]; }
  struct Known { uint32_t mac; uint8_t last, first; };  // cycles since it sent last and first

  bool ok_;
  int id_, nodes_;
  uint8_t ring_;
  uint32_t mac_;
  uint16_t boot_, cycle_ = 0;
  uint32_t dice_;
  uint32_t start_ = 0, wait_ = 0;
  bool synced_ = false, sent_ = false;
  uint8_t age_ = 0, up_ = 0, mismatch_ = 0;
  int tell_ = 0, share_ = 0;
  int8_t heard_[MAX_NODES] = {};
  Known known_[MAX_NODES][2] = {};  // the last two boards that used each number
  uint8_t doubled_[MAX_NODES] = {};  // cycles until we stop saying so
};

}  // namespace ring
