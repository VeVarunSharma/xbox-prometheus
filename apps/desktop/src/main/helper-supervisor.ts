import { randomUUID } from "node:crypto";
import { EventEmitter } from "node:events";
import path from "node:path";
import readline from "node:readline";
import { type ChildProcessWithoutNullStreams, spawn } from "node:child_process";

import {
  type AppConfig,
  type ClientMessage,
  type HelperMessage,
  clientMessageSchema,
  decodeHelperMessage,
  PROTOCOL_VERSION,
} from "@xbox-prometheus/protocol";
import { app } from "electron";

type PayloadFor<T extends ClientMessage["type"]> = Extract<
  ClientMessage,
  { type: T }
>["payload"];

type PendingConfig = {
  resolve: () => void;
  reject: (error: Error) => void;
  timeout: NodeJS.Timeout;
};

type FirstReady = {
  resolve: () => void;
  reject: (error: Error) => void;
};

export type SupervisorState = "starting" | "ready" | "degraded" | "stopped";

export class HelperSupervisor extends EventEmitter {
  private child: ChildProcessWithoutNullStreams | null = null;
  private sequence = 0;
  private desiredConfig: AppConfig | null = null;
  private pendingConfigs = new Map<string, PendingConfig>();
  private state: SupervisorState = "stopped";
  private stopping = false;
  private crashTimes: number[] = [];
  private restartTimer: NodeJS.Timeout | null = null;
  private heartbeatTimer: NodeJS.Timeout | null = null;
  private handshakeTimer: NodeJS.Timeout | null = null;
  private lastPongAt = 0;
  private firstReady: FirstReady | null = null;

  get currentState(): SupervisorState {
    return this.state;
  }

  start(config: AppConfig): Promise<void> {
    if (this.child) {
      return Promise.resolve();
    }
    this.desiredConfig = config;
    this.stopping = false;
    this.setState("starting");

    const ready = new Promise<void>((resolve, reject) => {
      this.firstReady = { resolve, reject };
    });
    this.spawnChild();
    return ready;
  }

  async applyConfig(config: AppConfig): Promise<void> {
    await this.sendConfig(config);
    this.desiredConfig = config;
  }

  setDesiredConfig(config: AppConfig): void {
    this.desiredConfig = config;
  }

  setSuspended(suspended: boolean, reason: string): void {
    if (reason === "sleep_resume") {
      this.lastPongAt = Date.now();
    }
    this.send("set_suspended", { suspended, reason });
  }

  acknowledgeOverlay(sessionId: string): void {
    this.send("overlay_ack", { sessionId });
  }

  simulateInput(payload: PayloadFor<"simulate_input">): void {
    this.send("simulate_input", payload);
  }

  async stop(): Promise<void> {
    this.stopping = true;
    if (this.restartTimer) {
      clearTimeout(this.restartTimer);
      this.restartTimer = null;
    }
    this.clearLivenessTimers();

    const child = this.child;
    if (!child) {
      this.setState("stopped");
      return;
    }

    const exited = new Promise<void>((resolve) =>
      child.once("close", () => resolve()),
    );
    try {
      this.send("shutdown", {});
    } catch (error) {
      this.emit("error", error);
    }
    const timeout = setTimeout(() => child.kill(), 1_500);
    await exited;
    clearTimeout(timeout);
    this.child = null;
    this.setState("stopped");
  }

  private spawnChild(): void {
    const helperPath = resolveHelperPath();
    const helperArguments: string[] = [];
    if (process.env.XBOX_PROMETHEUS_SIMULATE === "1") {
      helperArguments.push("--simulate");
    }
    if (process.env.XBOX_PROMETHEUS_DRY_RUN === "1") {
      helperArguments.push("--dry-run");
    }

    let child: ChildProcessWithoutNullStreams;
    try {
      child = spawn(helperPath, helperArguments, {
        stdio: ["pipe", "pipe", "pipe"],
        windowsHide: true,
      });
    } catch (error) {
      this.failStartup(toError(error));
      return;
    }
    this.child = child;

    const lines = readline.createInterface({ input: child.stdout });
    lines.on("line", (line) => this.handleLine(line));
    child.stderr.setEncoding("utf8");
    child.stderr.on("data", (chunk: string) => {
      for (const line of chunk.trimEnd().split(/\r?\n/u)) {
        if (line) {
          console.error(`[controller-helper] ${line}`);
        }
      }
    });
    child.stdin.on("error", (error) => this.handlePipeError(child, error));
    child.on("error", (error) => this.emit("error", error));
    child.on("close", (code, signal) => this.handleExit(code, signal));

    this.send("hello", {
      appVersion: app.getVersion(),
      supportedVersions: [PROTOCOL_VERSION],
    });
    this.handshakeTimer = setTimeout(() => {
      this.emit("error", new Error("Controller helper handshake timed out"));
      child.kill();
    }, 5_000);
  }

  private handleLine(line: string): void {
    let message: HelperMessage;
    try {
      message = decodeHelperMessage(line);
    } catch (error) {
      this.emit("error", toError(error));
      this.child?.kill();
      return;
    }

    switch (message.type) {
      case "hello_ack": {
        this.clearHandshakeTimer();
        this.startHeartbeat();
        const config = this.desiredConfig;
        if (!config) {
          this.failStartup(
            new Error("No desired helper configuration is available"),
          );
          return;
        }
        void this.sendConfig(config)
          .then(() => {
            this.setState("ready");
            this.firstReady?.resolve();
            this.firstReady = null;
          })
          .catch((error: unknown) => this.failStartup(toError(error)));
        break;
      }
      case "config_applied": {
        const pending = this.pendingConfigs.get(message.payload.revision);
        if (pending) {
          clearTimeout(pending.timeout);
          this.pendingConfigs.delete(message.payload.revision);
          pending.resolve();
        }
        break;
      }
      case "pong":
        this.lastPongAt = Date.now();
        break;
      case "config_rejected": {
        const pending = this.pendingConfigs.get(message.payload.revision);
        if (pending) {
          clearTimeout(pending.timeout);
          this.pendingConfigs.delete(message.payload.revision);
          pending.reject(new Error(message.payload.message));
        }
        break;
      }
    }

    this.emit("message", message);
  }

  private sendConfig(config: AppConfig): Promise<void> {
    const revision = randomUUID();
    const response = new Promise<void>((resolve, reject) => {
      const timeout = setTimeout(() => {
        this.pendingConfigs.delete(revision);
        this.child?.kill();
        reject(new Error("Timed out applying helper configuration"));
      }, 5_000);
      this.pendingConfigs.set(revision, { resolve, reject, timeout });
    });
    try {
      this.send("apply_config", { revision, config });
    } catch (error) {
      const pending = this.pendingConfigs.get(revision);
      if (pending) {
        clearTimeout(pending.timeout);
        this.pendingConfigs.delete(revision);
        pending.reject(toError(error));
      }
    }
    return response;
  }

  private send<T extends ClientMessage["type"]>(
    type: T,
    payload: PayloadFor<T>,
  ): void {
    const child = this.child;
    if (!child?.stdin.writable) {
      throw new Error("Controller helper is not writable");
    }
    const message = clientMessageSchema.parse({
      protocolVersion: PROTOCOL_VERSION,
      id: randomUUID(),
      seq: this.sequence,
      timestampMs: Date.now(),
      type,
      payload,
    });
    this.sequence += 1;
    child.stdin.write(`${JSON.stringify(message)}\n`, "utf8", (error) => {
      if (error) {
        this.handlePipeError(child, error);
      }
    });
  }

  private handleExit(code: number | null, signal: NodeJS.Signals | null): void {
    this.child = null;
    this.clearLivenessTimers();
    const exitError = new Error(
      `Controller helper exited with code ${String(code)} and signal ${String(signal)}`,
    );
    for (const pending of this.pendingConfigs.values()) {
      clearTimeout(pending.timeout);
      pending.reject(exitError);
    }
    this.pendingConfigs.clear();

    if (this.stopping) {
      this.setState("stopped");
      return;
    }

    const now = Date.now();
    this.crashTimes = this.crashTimes.filter((time) => now - time < 60_000);
    this.crashTimes.push(now);
    if (this.crashTimes.length >= 3) {
      this.setState("degraded");
      this.failStartup(
        new Error(
          "Controller helper entered a crash loop and was left stopped",
        ),
      );
      return;
    }

    this.setState("starting");
    const delay = 250 * 2 ** (this.crashTimes.length - 1);
    this.restartTimer = setTimeout(() => {
      this.restartTimer = null;
      this.spawnChild();
    }, delay);
  }

  private startHeartbeat(): void {
    this.stopHeartbeat();
    this.lastPongAt = Date.now();
    this.heartbeatTimer = setInterval(() => {
      if (Date.now() - this.lastPongAt > 3_000) {
        this.emit("error", new Error("Controller helper stopped responding"));
        this.child?.kill();
        return;
      }
      try {
        this.send("heartbeat", {});
      } catch (error) {
        this.emit("error", error);
      }
    }, 1_000);
  }

  private stopHeartbeat(): void {
    if (this.heartbeatTimer) {
      clearInterval(this.heartbeatTimer);
      this.heartbeatTimer = null;
    }
  }

  private clearHandshakeTimer(): void {
    if (this.handshakeTimer) {
      clearTimeout(this.handshakeTimer);
      this.handshakeTimer = null;
    }
  }

  private clearLivenessTimers(): void {
    this.stopHeartbeat();
    this.clearHandshakeTimer();
  }

  private handlePipeError(
    child: ChildProcessWithoutNullStreams,
    error: Error,
  ): void {
    if (this.stopping || this.child !== child) {
      return;
    }
    this.emit("error", error);
    child.kill();
  }

  private setState(state: SupervisorState): void {
    this.state = state;
    this.emit("state", state);
  }

  private failStartup(error: Error): void {
    this.firstReady?.reject(error);
    this.firstReady = null;
    this.emit("error", error);
  }
}

function resolveHelperPath(): string {
  if (process.env.XBOX_PROMETHEUS_HELPER_PATH) {
    return process.env.XBOX_PROMETHEUS_HELPER_PATH;
  }
  const fileName =
    process.platform === "win32"
      ? "controller-helper.exe"
      : "controller-helper";
  return app.isPackaged
    ? path.join(process.resourcesPath, "sidecar", fileName)
    : path.resolve(app.getAppPath(), "../../target/debug", fileName);
}

function toError(error: unknown): Error {
  return error instanceof Error ? error : new Error(String(error));
}
