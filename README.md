# Prometheus Controller

Prometheus Controller turns one Xbox One or Xbox Series controller into a
system-wide pointer, shortcut pad, and eight-segment radial command wheel on
macOS and Windows.

The Electron application provides settings, profiles, onboarding, tray
controls, and a focusless overlay. A bundled Rust helper handles SDL controller
input and native CoreGraphics or `SendInput` output. A second invocation of the
same helper acts as a best-effort watchdog for synthetic held inputs.

## Current capabilities

- Calibrated right-stick pointer movement with configurable acceleration.
- Left-stick scrolling and configurable mouse or keyboard button mappings.
- LT plus right-stick radial selection with exactly-once text insertion.
- Terminal allowlisting and foreground-target validation.
- General and Copilot CLI starter profiles.
- Controller hot-plug, suspension, launch-at-login, and helper restart handling.
- Universal macOS and Windows x64 packaging pipelines.

The wheel rejects line breaks and never synthesizes Enter. Holding View and
Menu for two seconds suspends all controller output.

## Default controls

General and Copilot CLI use the same default controls:

| Controller input | Default action                              |
| ---------------- | ------------------------------------------- |
| Right stick      | Move the pointer                            |
| Left stick       | Scroll                                      |
| RT               | Left click (press at 0.65; release at 0.45) |
| Right bumper     | Right click                                 |
| A                | Left click                                  |
| B                | Escape                                      |
| Y                | Slash (one keypress; never Enter)           |
| X                | Command on macOS or Windows key on Windows  |
| Left bumper      | Tab (hold X and tap to switch applications) |
| View             | Control+Shift+Backtick                      |
| D-pad            | Matching arrow key                          |
| LT               | Open the radial wheel                       |

Hold LT to open the wheel, point the right stick toward one of its eight
segments, then release LT to insert that segment's configured text exactly
once. Text is inserted without Enter. Press B before releasing LT to cancel the
wheel; B does not emit Escape while the wheel is open.

## Development

Prerequisites:

- Node.js 22-26 and pnpm 10.
- Rust 1.85 or later installed through `rustup`.
- CMake and SDL 3 for local helper builds.
- macOS 15 or later, or Windows 11 24H2 or later.

```bash
pnpm install
pnpm test
pnpm build
npm run dev
```

`npm run dev` starts Vite and Electron together. Renderer changes use React
Fast Refresh; restart the command after changing Electron main, preload, or
Rust helper code.

On macOS with Homebrew:

```bash
brew install cmake ninja sdl3
```

Run the desktop UI against a simulated controller without injecting input:

```bash
XBOX_PROMETHEUS_SIMULATE=1 XBOX_PROMETHEUS_DRY_RUN=1 pnpm dev
```

## Distribution

Release builds use a bundled SDL library and place the native helper outside
the Electron ASAR.

```bash
pnpm --filter @xbox-prometheus/desktop dist:mac
pnpm --filter @xbox-prometheus/desktop dist:win
```

macOS release builds require Developer ID and notarization credentials. Windows
release builds require an Authenticode certificate and
`WINDOWS_PUBLISHER_NAME`.

See [architecture](docs/architecture.md), [testing](docs/testing.md), and
[platform limitations](docs/platform-limitations.md) for operational details.

Xbox is a trademark of Microsoft Corporation. This project is not affiliated
with or endorsed by Microsoft.
