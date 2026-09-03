import { useEffect, useMemo, useState } from "react";

import {
  CONTROLLER_BUTTONS,
  AppConfig,
  Binding,
  ControllerButton,
  Profile,
} from "@xbox-prometheus/protocol";
import type { RuntimeStatus } from "../../shared/api.js";

const controllerButtons: readonly ControllerButton[] = CONTROLLER_BUTTONS;

const initialStatus: RuntimeStatus = {
  helper: "starting",
  reason: null,
  controller: null,
  accessibility: "unknown",
  metrics: null,
};

export function SettingsApp() {
  const [config, setConfig] = useState<AppConfig | null>(null);
  const [status, setStatus] = useState(initialStatus);
  const [saving, setSaving] = useState(false);
  const [message, setMessage] = useState<string | null>(null);

  useEffect(() => {
    let active = true;
    void Promise.all([
      window.prometheus.getConfig(),
      window.prometheus.getRuntimeStatus(),
    ]).then(([loadedConfig, loadedStatus]) => {
      if (active) {
        setConfig(loadedConfig);
        setStatus(loadedStatus);
      }
    });
    const unsubscribe = window.prometheus.onRuntimeStatus(setStatus);
    const unsubscribeConfig = window.prometheus.onConfigChanged(setConfig);
    return () => {
      active = false;
      unsubscribe();
      unsubscribeConfig();
    };
  }, []);

  const activeProfile = useMemo(
    () =>
      config?.profiles.find(
        (profile) => profile.id === config.activeProfileId,
      ) ?? null,
    [config],
  );

  if (!config || !activeProfile) {
    return (
      <main className="loading">
        <div className="spinner" />
        <p>Starting controller service…</p>
      </main>
    );
  }

  const save = async (): Promise<void> => {
    setSaving(true);
    setMessage(null);
    try {
      const saved = await window.prometheus.updateConfig(config);
      setConfig(saved);
      setMessage("Settings saved");
    } catch (error) {
      setMessage(error instanceof Error ? error.message : String(error));
    } finally {
      setSaving(false);
    }
  };

  const updateWheelEntry = (
    index: number,
    field: "label" | "text",
    value: string,
  ): void => {
    setConfig((current) => {
      if (!current) {
        return current;
      }
      return {
        ...current,
        profiles: current.profiles.map((profile) =>
          profile.id === current.activeProfileId
            ? {
                ...profile,
                wheel: profile.wheel.map((entry, entryIndex) =>
                  entryIndex === index ? { ...entry, [field]: value } : entry,
                ),
              }
            : profile,
        ),
      };
    });
  };

  const updateActiveProfile = (updated: Profile): void => {
    setConfig({
      ...config,
      profiles: config.profiles.map((profile) =>
        profile.id === updated.id ? updated : profile,
      ),
    });
  };

  const updateBinding = (index: number, binding: Binding): void => {
    updateActiveProfile({
      ...activeProfile,
      bindings: activeProfile.bindings.map((candidate, candidateIndex) =>
        candidateIndex === index ? binding : candidate,
      ),
    });
  };

  const addBinding = (): void => {
    const used = new Set(
      activeProfile.bindings.map((binding) => binding.input),
    );
    const input = controllerButtons.find((button) => !used.has(button));
    if (!input) {
      setMessage("Every controller button already has a mapping");
      return;
    }
    updateActiveProfile({
      ...activeProfile,
      bindings: [
        ...activeProfile.bindings,
        {
          input,
          action: {
            type: "key_chord",
            keys:
              window.prometheus.platform === "darwin"
                ? ["meta", "c"]
                : ["control", "c"],
            repeat: false,
          },
        },
      ],
    });
  };

  const duplicateProfile = (): void => {
    const id = `custom-${Date.now()}`;
    const duplicated: Profile = {
      ...activeProfile,
      id,
      name: `${activeProfile.name} Copy`,
      bindings: activeProfile.bindings.map((binding) => ({
        ...binding,
        action: { ...binding.action },
      })),
      wheel: activeProfile.wheel.map((entry, index) => ({
        ...entry,
        id: `${id}-${index + 1}`,
      })),
    };
    setConfig({
      ...config,
      activeProfileId: id,
      profiles: [...config.profiles, duplicated],
    });
  };

  const deleteProfile = (): void => {
    if (["general", "copilot-cli"].includes(activeProfile.id)) {
      setMessage("Starter profiles cannot be deleted");
      return;
    }
    const remaining = config.profiles.filter(
      (profile) => profile.id !== activeProfile.id,
    );
    const nextProfile = remaining[0];
    if (!nextProfile) {
      setMessage("At least one profile is required");
      return;
    }
    setConfig({
      ...config,
      activeProfileId: nextProfile.id,
      profiles: remaining,
    });
  };

  return (
    <main className="settings-shell">
      <header className="hero">
        <div>
          <p className="eyebrow">PROMETHEUS CONTROLLER</p>
          <h1>Command your desktop without leaving the controller.</h1>
          <p className="hero-copy">
            Pointer control, safe shortcuts, and an eight-segment command wheel
            powered by a native low-latency helper.
          </p>
        </div>
        <StatusPill status={status} />
      </header>

      <section className="status-grid">
        <StatusCard
          label="Controller"
          value={status.controller?.name ?? "Waiting for controller"}
          detail={status.controller?.id ?? "Connect one Xbox controller"}
          action={
            status.controller &&
            status.controller.id !== config.activeControllerId
              ? {
                  label: "Use this controller",
                  run: () =>
                    setConfig({
                      ...config,
                      activeControllerId: status.controller?.id ?? null,
                    }),
                }
              : undefined
          }
        />
        <StatusCard
          label="Native helper"
          value={capitalize(status.helper)}
          detail={
            status.reason ??
            (status.metrics
              ? `${status.metrics.inputLoopHz.toFixed(0)} Hz · ${status.metrics.processingP95Ms.toFixed(2)} ms p95`
              : "Versioned local IPC")
          }
        />
        <StatusCard
          label="Accessibility"
          value={formatAccessibility(status.accessibility)}
          detail={
            window.prometheus.platform === "darwin"
              ? "Required for pointer and keyboard output"
              : "Windows SendInput"
          }
          action={
            status.accessibility === "denied"
              ? {
                  label: "Open Settings",
                  run: () => void window.prometheus.openAccessibilitySettings(),
                }
              : undefined
          }
        />
      </section>

      <section className="panel controls-panel">
        <div>
          <p className="section-kicker">RUNTIME</p>
          <h2>Controller input</h2>
          <p>View + Menu held for two seconds always suspends input.</p>
        </div>
        <button
          className={config.suspended ? "primary" : "danger"}
          onClick={() => {
            void window.prometheus
              .setSuspended(!config.suspended)
              .then(setConfig)
              .catch((error: unknown) =>
                setMessage(
                  error instanceof Error ? error.message : String(error),
                ),
              );
          }}
        >
          {config.suspended ? "Resume input" : "Suspend input"}
        </button>
      </section>

      <section className="two-column">
        <article className="panel">
          <p className="section-kicker">PROFILE</p>
          <h2>Active mapping</h2>
          <label>
            Profile
            <select
              value={config.activeProfileId}
              onChange={(event) =>
                setConfig({ ...config, activeProfileId: event.target.value })
              }
            >
              {config.profiles.map((profile) => (
                <option key={profile.id} value={profile.id}>
                  {profile.name}
                </option>
              ))}
            </select>
          </label>
          {!["general", "copilot-cli"].includes(activeProfile.id) ? (
            <label>
              Profile name
              <input
                value={activeProfile.name}
                maxLength={64}
                onChange={(event) =>
                  updateActiveProfile({
                    ...activeProfile,
                    name: event.target.value,
                  })
                }
              />
            </label>
          ) : null}
          <div className="button-row">
            <button onClick={duplicateProfile}>Duplicate profile</button>
            {!["general", "copilot-cli"].includes(activeProfile.id) ? (
              <button className="text-danger" onClick={deleteProfile}>
                Delete
              </button>
            ) : null}
          </div>
          <label className="check-row">
            <input
              type="checkbox"
              checked={config.launchAtLogin}
              onChange={(event) =>
                setConfig({ ...config, launchAtLogin: event.target.checked })
              }
            />
            Launch after sign-in
          </label>
        </article>

        <article className="panel">
          <p className="section-kicker">POINTER</p>
          <h2>Motion curve</h2>
          <RangeField
            label="Dead zone"
            value={config.pointer.stick.deadZone}
            min={0}
            max={0.5}
            step={0.01}
            onChange={(deadZone) =>
              setConfig({
                ...config,
                pointer: {
                  ...config.pointer,
                  stick: { ...config.pointer.stick, deadZone },
                },
              })
            }
          />
          <RangeField
            label="Horizontal center"
            value={config.pointer.stick.centerX}
            min={-0.25}
            max={0.25}
            step={0.01}
            onChange={(centerX) =>
              setConfig({
                ...config,
                pointer: {
                  ...config.pointer,
                  stick: { ...config.pointer.stick, centerX },
                },
              })
            }
          />
          <RangeField
            label="Vertical center"
            value={config.pointer.stick.centerY}
            min={-0.25}
            max={0.25}
            step={0.01}
            onChange={(centerY) =>
              setConfig({
                ...config,
                pointer: {
                  ...config.pointer,
                  stick: { ...config.pointer.stick, centerY },
                },
              })
            }
          />
          <RangeField
            label="Top speed"
            value={config.pointer.maxSpeedPixelsPerSecond}
            min={100}
            max={5000}
            step={50}
            suffix=" px/s"
            onChange={(maxSpeedPixelsPerSecond) =>
              setConfig({
                ...config,
                pointer: { ...config.pointer, maxSpeedPixelsPerSecond },
              })
            }
          />
          <RangeField
            label="Acceleration"
            value={config.pointer.accelerationExponent}
            min={1}
            max={3}
            step={0.1}
            onChange={(accelerationExponent) =>
              setConfig({
                ...config,
                pointer: { ...config.pointer, accelerationExponent },
              })
            }
          />
          <RangeField
            label="Scroll speed"
            value={config.scroll.linesPerSecond}
            min={1}
            max={100}
            step={1}
            suffix=" lines/s"
            onChange={(linesPerSecond) =>
              setConfig({
                ...config,
                scroll: { ...config.scroll, linesPerSecond },
              })
            }
          />
        </article>
      </section>

      <section className="panel">
        <div className="section-heading">
          <div>
            <p className="section-kicker">BUTTONS</p>
            <h2>Mouse and shortcut mappings</h2>
          </div>
          <button onClick={addBinding}>Add mapping</button>
        </div>
        <div className="binding-list">
          {activeProfile.bindings.map((binding, index) => (
            <div className="binding-row" key={`${binding.input}-${index}`}>
              <select
                aria-label={`Mapping ${index + 1} controller button`}
                value={binding.input}
                onChange={(event) =>
                  updateBinding(index, {
                    ...binding,
                    input: parseControllerButton(event.target.value),
                  })
                }
              >
                {controllerButtons.map((button) => (
                  <option key={button} value={button}>
                    {formatButton(button)}
                  </option>
                ))}
              </select>
              <select
                aria-label={`Mapping ${index + 1} action type`}
                value={binding.action.type}
                onChange={(event) =>
                  updateBinding(index, {
                    input: binding.input,
                    action:
                      event.target.value === "mouse_button"
                        ? { type: "mouse_button", button: "left" }
                        : {
                            type: "key_chord",
                            keys:
                              window.prometheus.platform === "darwin"
                                ? ["meta", "c"]
                                : ["control", "c"],
                            repeat: false,
                          },
                  })
                }
              >
                <option value="mouse_button">Mouse button</option>
                <option value="key_chord">Keyboard shortcut</option>
              </select>
              {binding.action.type === "mouse_button" ? (
                <select
                  aria-label={`Mapping ${index + 1} mouse button`}
                  value={binding.action.button}
                  onChange={(event) =>
                    updateBinding(index, {
                      input: binding.input,
                      action: {
                        type: "mouse_button",
                        button: parseMouseButton(event.target.value),
                      },
                    })
                  }
                >
                  <option value="left">Left click</option>
                  <option value="right">Right click</option>
                  <option value="middle">Middle click</option>
                </select>
              ) : (
                <input
                  aria-label={`Mapping ${index + 1} keyboard shortcut`}
                  value={binding.action.keys.join(" + ")}
                  placeholder="control + shift + p"
                  onChange={(event) =>
                    updateBinding(index, {
                      input: binding.input,
                      action: {
                        type: "key_chord",
                        keys: event.target.value
                          .split(/[+,]/u)
                          .map((key) => key.trim().toLowerCase())
                          .filter(Boolean),
                        repeat: false,
                      },
                    })
                  }
                />
              )}
              <button
                className="icon-button"
                aria-label={`Remove mapping ${index + 1}`}
                onClick={() =>
                  updateActiveProfile({
                    ...activeProfile,
                    bindings: activeProfile.bindings.filter(
                      (_candidate, candidateIndex) => candidateIndex !== index,
                    ),
                  })
                }
              >
                Remove
              </button>
            </div>
          ))}
        </div>
      </section>

      <section className="panel">
        <div className="section-heading">
          <div>
            <p className="section-kicker">LT + RIGHT STICK</p>
            <h2>Radial command wheel</h2>
          </div>
          <p>
            Text is inserted only when focus remains on an enabled terminal.
          </p>
        </div>
        <div className="wheel-editor">
          {activeProfile.wheel.map((entry, index) => (
            <div className="wheel-entry" key={entry.id}>
              <span>{index + 1}</span>
              <input
                aria-label={`Command ${index + 1} label`}
                value={entry.label}
                maxLength={48}
                onChange={(event) =>
                  updateWheelEntry(index, "label", event.target.value)
                }
              />
              <textarea
                aria-label={`Command ${index + 1} text`}
                value={entry.text}
                maxLength={1024}
                rows={2}
                onChange={(event) =>
                  updateWheelEntry(
                    index,
                    "text",
                    event.target.value.replace(/[\r\n\u0000]/gu, ""),
                  )
                }
              />
            </div>
          ))}
        </div>
      </section>

      <section className="panel">
        <div className="section-heading">
          <div>
            <p className="section-kicker">SAFETY</p>
            <h2>Allowed terminal targets</h2>
          </div>
          <p>Wheel text is blocked in every application not enabled here.</p>
        </div>
        <div className="target-list">
          {config.terminalTargets
            .filter((target) => target.platform === window.prometheus.platform)
            .map((target) => (
              <label
                className="target-row"
                key={`${target.platform}-${target.id}`}
              >
                <input
                  type="checkbox"
                  checked={target.enabled}
                  onChange={(event) =>
                    setConfig({
                      ...config,
                      terminalTargets: config.terminalTargets.map(
                        (candidate) =>
                          candidate === target
                            ? { ...candidate, enabled: event.target.checked }
                            : candidate,
                      ),
                    })
                  }
                />
                <span>
                  <strong>{target.label}</strong>
                  <small>{target.id}</small>
                </span>
              </label>
            ))}
        </div>
        <div className="uninstall-row">
          <div>
            <strong>Prepare for uninstall</strong>
            <p>
              Disable launch-at-login, stop the helper, and remove app-owned
              settings before moving the application to Trash.
            </p>
          </div>
          <button
            className="text-danger"
            onClick={() => {
              if (
                window.confirm(
                  "Remove Prometheus Controller settings and quit the application?",
                )
              ) {
                void window.prometheus
                  .prepareForUninstall()
                  .catch((error: unknown) =>
                    setMessage(
                      error instanceof Error ? error.message : String(error),
                    ),
                  );
              }
            }}
          >
            Remove app data
          </button>
        </div>
      </section>

      <footer className="save-bar">
        <span className={message?.includes("saved") ? "success" : "error"}>
          {message}
        </span>
        <button
          className="primary"
          disabled={saving}
          onClick={() => void save()}
        >
          {saving ? "Applying…" : "Save and apply"}
        </button>
      </footer>
    </main>
  );
}

function StatusPill({ status }: { status: RuntimeStatus }) {
  const healthy = status.helper === "ready" && !status.reason;
  return (
    <div className={`status-pill ${healthy ? "healthy" : "attention"}`}>
      <span />
      {healthy ? "Ready" : capitalize(status.helper)}
    </div>
  );
}

function StatusCard({
  label,
  value,
  detail,
  action,
}: {
  label: string;
  value: string;
  detail: string;
  action?: { label: string; run(): void } | undefined;
}) {
  return (
    <article className="status-card">
      <p>{label}</p>
      <strong>{value}</strong>
      <small>{detail}</small>
      {action ? <button onClick={action.run}>{action.label}</button> : null}
    </article>
  );
}

function RangeField({
  label,
  value,
  min,
  max,
  step,
  suffix = "",
  onChange,
}: {
  label: string;
  value: number;
  min: number;
  max: number;
  step: number;
  suffix?: string;
  onChange(value: number): void;
}) {
  return (
    <label className="range-field">
      <span>
        {label}
        <output>
          {value}
          {suffix}
        </output>
      </span>
      <input
        type="range"
        value={value}
        min={min}
        max={max}
        step={step}
        onChange={(event) => onChange(Number(event.target.value))}
      />
    </label>
  );
}

function capitalize(value: string): string {
  return `${value.charAt(0).toUpperCase()}${value.slice(1)}`;
}

function formatAccessibility(value: RuntimeStatus["accessibility"]): string {
  return value === "not_required" ? "Not required" : capitalize(value);
}

function formatButton(button: ControllerButton): string {
  return button.split("_").map(capitalize).join(" ");
}

function parseControllerButton(value: string): ControllerButton {
  const button = controllerButtons.find((candidate) => candidate === value);
  if (!button) {
    throw new Error(`Unsupported controller button: ${value}`);
  }
  return button;
}

function parseMouseButton(value: string): "left" | "right" | "middle" {
  const button = ["left", "right", "middle"].find(
    (candidate) => candidate === value,
  );
  if (button === "left" || button === "right" || button === "middle") {
    return button;
  }
  throw new Error(`Unsupported mouse button: ${value}`);
}
