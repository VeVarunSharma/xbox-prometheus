# Testing and acceptance

## Automated coverage

`pnpm test` runs:

- Rust unit tests for calibration, pointer curves, mappings, emergency
  suspension, exact shortcut press/release order, trigger hysteresis, wheel
  hysteresis, overlay acknowledgement, and exactly-once execution.
- TypeScript configuration, schema/IPC alignment, and atomic one-time v1-to-v2
  persistence migration tests.
- A cross-language NDJSON integration test that starts the Rust helper,
  performs the version handshake, applies the TypeScript configuration, and
  drives a simulated wheel session.

`pnpm build` type-checks and bundles protocol, main, preload, and renderer code.
CI additionally builds the bundled SDL helper and platform package layouts.

## Manual hardware matrix

Before a public release, test Xbox One model 1708, Xbox Series, and Elite Series
2 controllers where available. Exercise USB and Bluetooth on Apple silicon,
Intel macOS, and Windows 11 x64.

Each hardware run must cover:

1. Cold start with the controller attached and detached.
2. Twenty-five disconnect and reconnect cycles.
3. Neutral-stick drift for ten minutes.
4. Pointer, both clicks, drag, scroll, shortcuts, and every wheel segment.
5. Wheel cancellation by centering, B, focus change, and overlay timeout.
6. Sleep and wake, permission removal, helper termination, and app termination.
7. Terminal, Windows Terminal where applicable, and Copilot CLI text insertion.
   Test VS Code only as an explicit opt-in target.

## Release thresholds

| Area                 | Threshold                                                         |
| -------------------- | ----------------------------------------------------------------- |
| Pointer updates      | At least 60 Hz while deflected                                    |
| Helper processing    | 16 ms or less at p95, excluding OS dispatch                       |
| Overlay display      | 100 ms or less at p95 without changing foreground focus           |
| Controlled cleanup   | All tracked outputs released within 100 ms                        |
| Helper crash cleanup | Watchdog recovery within 500 ms                                   |
| Wheel behavior       | One insertion per activation and zero on every cancellation       |
| Reliability          | Eight-hour soak without drift, stuck outputs, or unbounded growth |
| Installation         | One platform installer with no external runtime or driver         |

Hardware latency must be captured from helper monotonic timestamps rather than
Electron render timing.
