# Potential experiments

All are proposals, not purchased hardware or validated designs. Start with low-voltage, non-safety-critical, USB-powered projects using commercial dev modules. No cloud API or personal surveillance by default.

## 1. Fleet lantern (first candidate)
A small physical desk status light for CI or backups. Select a mock or explicitly provided aggregate state (idle, busy, done, needs attention), display it with lights. No prompts, individual activity, content, or presence tracking. Existing Devvy/Fleety machine-level summaries can supply an optional local feed later. Compare a stock dev board and off-the-shelf LED vs a tiny carrier, printable diffuser/enclosure, USB port alignment, accessible indicator colors. Validate disconnected/incorrect nets, missing BOM, obstructed port and stale fabrication output. Use synthetic status only in CI. Local model qualification.

## 2. Numinous math dial
Physical knob and button to adjust a curve parameter or choose a math room, see visual response on desktop. Simple serial link and reversible local mappings; no account. Optional small display and custom PCB when justified. Tests mechanical fit, encoder/button mapping, signal revisions, firmware protocol and printed enclosure fit. First use case for physical creative collaboration rather than another productivity dashboard.

## 3. Viben desktop controller
USB desktop controller for a small jam session: encoder/buttons and LED status, optional display. Use existing MIDI or local protocol if appropriate, no microphone or network required. Compare stock dev kits and a two-part enclosure with the custom PCB variant. Verify dimensions, controls, firmware behavior, device USB support, build instructions and BOM; no assumption of firmware flashing authorization.

## 4. Mochi breakfast/dinner reminder
A little cat-themed desk clock with two simple optional reminders; whimsical Haru treat button as a separate joke, no automated feeding or pet monitoring. Useful mechanical exercise for a 3D-printed figurine-like enclosure, simple controls and local settings. Keep real photos out of fixtures.

## 5. Annex pier lantern
A tiny physical ambient lamp with a manual "open for conversation" setting or manually posted opt-in room signal. No automatic inference of presence, identity or attention. Locally controlled; network integration optional. Aim for a pleasant object, silence allowed. No connection to private Annex during initial testing.

## 6. Advanced prototype: modular desk console
Candidate frontier-harness challenge: replace status-light fixture with a low-voltage dev-board based control panel containing an independently sourced small display, buttons/encoder, LEDs and exposed connectors, a custom carrier and two-piece enclosure with sufficient clearance. Require reliable schematic/PCB connectivity, correct component footprints/datasheets, included firmware build/test, mechanical fit and assembly files. Use exact component ratings, qualified layout/return-path constraints and independent checks; do not invent arbitrary complexity or claim a radio/EMC-certified design. Compare custom vs commercial module and measure rework. A good frontier result is verified output or an honest blocker, not a persuasive narrative.

## Evaluation
For each tier, freeze goal, part references, budget, tool versions, artifacts, tests, and permitted operations. Compare local model (e.g. exact Qwen-family checkpoint on suitable hardware), frontier harness (Codex or equivalent user-authorized provider), and no-model baseline. Same acceptance gates. Record completion, correct artifacts against independent checks, defect discovery, recovery from injected benign failures, measured elapsed time, tool calls, model usage if available, approximate cost and unknowns. Use offline simulations and mocks; physically test only with separate authorization. Distinguish capability of the model from tool availability and harness quality; avoid performance rankings from incomparable task budgets.
