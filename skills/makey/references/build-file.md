# makey.build.json

```json
{
  "name": "Window Minder",
  "idea": "Tells me when to open a window",
  "board": "auto",
  "parts": [
    { "id": "screen", "part": "oled-1.3" },
    { "id": "air", "part": "co2" },
    { "id": "glow", "part": "leds", "count": 8 }
  ],
  "case": { "wall_mm": 2.4, "printer_mm": [180, 180, 180] },
  "carrier": "auto"
}
```

| Field | Meaning |
| --- | --- |
| `name`, `idea` | Shown in the guide. `idea` is the person's own words. |
| `board` | `auto` picks the board that needs least soldering, then one in stock, then the cheapest. |
| `parts[].id` | The variable name in code. Lowercase letters, digits and `_`. |
| `parts[].part` | From `makey parts`. |
| `parts[].count` | Number of LEDs. Required for `leds`, refused for anything else. |
| `case.printer_mm` | Build volume of the person's printer. Ask if the case is large. |
| `carrier` | `auto` makes a circuit board when a part needs wires. `none` solders wires straight to the controller. |
| `wireless` | `true` if the program uses Wi-Fi or Bluetooth, so its extra current is counted. Default `false`. |
| `how_to_use` | Lines for the guide: where to put it, and what each control does. Write these once the program is finished. |

Only `name`, `idea` and `parts` are required. Unknown fields are refused.

## When the design is refused

| Message | What to do |
| --- | --- |
| `I2C_ADDRESS_CONFLICT` | Two parts share an address and cannot be changed. Drop one or use a different part. |
| `POWER_BUDGET` | Too much current for the board's regulator or the USB supply. Use fewer parts or LEDs, or drop `wireless`. |
| `PINS_EXHAUSTED` | Too many wired parts. Use ones with a STEMMA QT cable. |
| `CASE_TOO_BIG_TO_PRINT` | Fewer parts, or set the right `printer_mm`. |

A `do_first` line means the person must solder a small jumper to change an address. Tell them, and offer a design that avoids it if there is one.
