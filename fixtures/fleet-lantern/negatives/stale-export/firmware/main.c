// Simulated Fleet Lantern carrier firmware (WS2812B external LED + ACK button)
// Synthetic aggregate CI/backup state only; zero telemetry.
#include <stdint.h>

typedef enum {
    LANTERN_IDLE = 0,
    LANTERN_BUSY = 1,
    LANTERN_DONE = 2,
    LANTERN_NEEDS_ATTENTION = 3
} lantern_state_t;

void lantern_render_ws2812b(lantern_state_t state, int ack_pressed, uint8_t rgb[3]) {
    if (ack_pressed && state == LANTERN_NEEDS_ATTENTION) {
        state = LANTERN_IDLE;
    }
    switch (state) {
        case LANTERN_IDLE: rgb[0] = 0; rgb[1] = 8; rgb[2] = 24; break;
        case LANTERN_BUSY: rgb[0] = 28; rgb[1] = 18; rgb[2] = 0; break;
        case LANTERN_DONE: rgb[0] = 0; rgb[1] = 32; rgb[2] = 8; break;
        case LANTERN_NEEDS_ATTENTION: rgb[0] = 40; rgb[1] = 4; rgb[2] = 0; break;
    }
}

// edited after export
