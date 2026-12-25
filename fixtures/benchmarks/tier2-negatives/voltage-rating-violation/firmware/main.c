// Simulated Modular Desk Console firmware for ESP32-S3-DevKitC-1 (USB-OTG capable)
// Supports serial control telemetry-free AND optional TinyUSB MIDI endpoint.
#include <stdint.h>

typedef struct {
    int32_t encoder_pos;
    uint8_t button_pressed;
    uint8_t led_mask;
} console_state_t;

void console_step(console_state_t *st, int8_t enc_delta, uint8_t btn) {
    st->encoder_pos += enc_delta;
    st->button_pressed = btn;
    st->led_mask = (uint8_t)((st->encoder_pos & 0x07));
}
