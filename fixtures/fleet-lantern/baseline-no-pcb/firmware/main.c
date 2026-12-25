// Simulated Fleet Lantern status controller (ESP32-C6 GPIO8 RGB LED)
// Aggregate synthetic status only; zero personal telemetry or cloud calls.
#include <stdint.h>

typedef enum {
    LANTERN_IDLE = 0,
    LANTERN_BUSY = 1,
    LANTERN_DONE = 2,
    LANTERN_NEEDS_ATTENTION = 3
} lantern_state_t;

void lantern_apply_state(lantern_state_t state, uint8_t *r, uint8_t *g, uint8_t *b) {
    switch (state) {
        case LANTERN_IDLE: *r = 0; *g = 8; *b = 24; break;
        case LANTERN_BUSY: *r = 28; *g = 18; *b = 0; break;
        case LANTERN_DONE: *r = 0; *g = 32; *b = 8; break;
        case LANTERN_NEEDS_ATTENTION: *r = 40; *g = 4; *b = 0; break;
    }
}
