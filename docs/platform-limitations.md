# Platform limitations

## macOS

Accessibility permission is required by the packaged Rust helper that posts
CoreGraphics events. Permission attribution can vary with process topology, so
every signed build must be tested from a clean account. The outer bundle ID,
Team ID, helper identifier, signing order, and nested-code layout must remain
stable across updates.

The overlay uses a nonactivating, click-through panel. Fullscreen Spaces are
supported on a best-effort basis; applications using exclusive or protected
surfaces may remain above the overlay.

Dragging, keyboard holds, and modifier state are event transitions rather than
process-owned leases. The watchdog reduces stuck-input risk but cannot recover
after power loss, logout, or force-killing every related process.

## Windows

The helper runs at normal user integrity. Windows UIPI blocks `SendInput` into
elevated applications, UAC prompts, the secure desktop, login screens, and
higher-integrity processes. Prometheus Controller does not request elevation or
`uiAccess`.

Unicode text uses `KEYEVENTF_UNICODE`. Applications that consume only raw input
may ignore it. True fullscreen-exclusive applications may cover the overlay.

VS Code is not enabled as a wheel target by default. Its editor and integrated
terminal share one process and top-level window, so the current foreground
validation cannot reliably distinguish them. Users may opt in only after
accepting that limitation.

## Both platforms

Only one active controller is supported. Secure screens, remote login sessions,
arbitrary shell execution, newline insertion, automatic per-application
profiles, Linux, and complete virtual-keyboard behavior are outside the first
release.
