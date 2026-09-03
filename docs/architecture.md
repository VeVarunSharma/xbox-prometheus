# Architecture

## Product boundary

Prometheus Controller supports one active Xbox One or Xbox Series controller in
the normal signed-in desktop session. It provides pointer movement, mouse
buttons, dragging, scrolling, keyboard shortcuts, profiles, and an eight-segment
radial wheel that inserts text without submitting it.

Kernel drivers, elevated services, secure desktops, account services, telemetry,
automatic application profile selection, arbitrary process execution, Linux,
and full keyboard replacement are outside the first release.

The initial support targets are macOS 15 or later on Apple silicon and Intel, and
Windows 11 24H2 or later on x64.

## Process model

The Electron main process owns persisted configuration, application windows,
the tray menu, launch-at-login, updates, and lifecycle supervision. Renderers
are sandboxed and access native features only through a typed preload bridge.

The Rust worker owns controller polling, calibration, mappings, state machines,
pressed-output tracking, and native input injection. It uses SDL 3 behind the
`ControllerSource` trait, CoreGraphics on macOS, and `SendInput` on Windows.
Electron and the worker communicate using versioned NDJSON over standard IO.

A second invocation of the same signed Rust binary can run in watchdog mode.
The watchdog mirrors synthetic held-output leases and releases them if the
worker exits or stops heartbeating. This limits, but cannot eliminate, stuck
input after common-mode failure or force-killing every application process.

## Locked implementation decisions

| Area             | Decision                                                                |
| ---------------- | ----------------------------------------------------------------------- |
| Controller input | SDL 3.4 through the `sdl3` Rust adapter                                 |
| Packaging        | Vite builds plus electron-builder 26                                    |
| Desktop runtime  | Electron 43 stable, React 19, TypeScript 7                              |
| macOS output     | CoreGraphics from the signed Rust helper                                |
| Windows output   | Non-elevated `SendInput`; elevated and secure targets unsupported       |
| Configuration    | Versioned JSON validated in Electron and Rust                           |
| Local protocol   | UTF-8 NDJSON with a major protocol handshake                            |
| Wheel safety     | Terminal allowlist, unchanged foreground target, no CR/LF, exactly once |
| Public identity  | “Prometheus Controller” pending final trademark review                  |

Persisted schema-v1 configuration is migrated to v2 only when no v2 file
exists. Migration replaces bindings only for the `general` and `copilot-cli`
profiles; profile names, wheels, custom profiles, and all global settings are
preserved.

## Safety invariants

1. Suspension, disconnect, configuration replacement, sleep, permission loss,
   and controlled shutdown release every synthetic held output.
2. The emergency View+Menu hold is evaluated before configurable mappings and
   only suspends.
3. A wheel action executes at most once and only after the overlay acknowledges
   the wheel session.
4. The overlay is focusless and click-through. If focus changes, the wheel
   action is cancelled.
5. Raw command text and configuration contents are never written to logs.
