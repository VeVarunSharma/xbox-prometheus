import { existsSync } from "node:fs";
import { rm } from "node:fs/promises";
import path from "node:path";

import type { AppConfig, HelperMessage } from "@xbox-prometheus/protocol";
import { appConfigSchema } from "@xbox-prometheus/protocol";
import {
  BrowserWindow,
  app,
  dialog,
  ipcMain,
  powerMonitor,
  shell,
} from "electron";
import { autoUpdater } from "electron-updater";

import type { RuntimeStatus } from "../shared/api.js";
import { ConfigStore } from "./config-store.js";
import { HelperSupervisor } from "./helper-supervisor.js";
import { createApplicationTray } from "./tray.js";
import { createSettingsWindow, OverlayController } from "./windows.js";

let config: AppConfig;
let configStore: ConfigStore;
let settingsWindow: BrowserWindow | null = null;
let trayRefresh: (() => void) | null = null;
let shuttingDown = false;
let shutdownComplete = false;
let configUpdateQueue: Promise<void> = Promise.resolve();
let helperSuspensionPending = false;
let safetySuspensionRequested = false;

const helper = new HelperSupervisor();
const overlay = new OverlayController();
let runtimeStatus: RuntimeStatus = {
  helper: "starting",
  reason: null,
  controller: null,
  accessibility: "unknown",
  metrics: null,
};

if (!app.requestSingleInstanceLock()) {
  app.quit();
} else {
  app.on("second-instance", () => showSettings());
  void app.whenReady().then(bootstrap).catch(handleFatalStartup);
}

function publishConfig(): void {
  for (const window of BrowserWindow.getAllWindows()) {
    window.webContents.send("config:changed", config);
  }
}

async function bootstrap(): Promise<void> {
  app.setName("Prometheus Controller");
  if (process.platform === "win32") {
    app.setAppUserModelId("com.vevarunsharma.prometheus-controller");
  }

  configStore = new ConfigStore(app.getPath("userData"));
  const loaded = await configStore.load();
  config = loaded.config;
  applyLoginItemSettings(config.launchAtLogin);
  installIpcHandlers();
  wireHelperEvents();
  await overlay.initialize();
  await helper.start(config);

  const tray = createApplicationTray(
    () => ({
      suspended: config.suspended,
      launchAtLogin: config.launchAtLogin,
    }),
    {
      showSettings,
      setSuspended: (suspended) => {
        void setUserSuspended(suspended).catch(showOperationError);
      },
      setLaunchAtLogin: (launchAtLogin) => {
        void setLaunchAtLogin(launchAtLogin).catch(showOperationError);
      },
      quit: () => app.quit(),
    },
  );
  trayRefresh = tray.refresh;

  if (loaded.recoveredFrom) {
    await dialog.showMessageBox({
      type: "warning",
      title: "Configuration recovered",
      message: "The saved configuration was invalid and has been replaced.",
      detail: `A backup was written to ${loaded.recoveredFrom}.`,
    });
  }

  if (!app.getLoginItemSettings().wasOpenedAtLogin) {
    showSettings();
  }
  configureUpdates();
}

function wireHelperEvents(): void {
  helper.on("state", (state: "starting" | "ready" | "degraded" | "stopped") => {
    runtimeStatus = { ...runtimeStatus, helper: state };
    if (state !== "ready") {
      overlay.hide();
    }
    publishRuntimeStatus();
  });
  helper.on("error", (error: Error) => {
    runtimeStatus = {
      ...runtimeStatus,
      helper: "degraded",
      reason: error.message,
    };
    publishRuntimeStatus();
    console.error(error);
  });
  helper.on("message", (message: HelperMessage) => {
    handleHelperMessage(message);
  });
}

function handleHelperMessage(message: HelperMessage): void {
  switch (message.type) {
    case "runtime":
      runtimeStatus = {
        ...runtimeStatus,
        helper: message.payload.state,
        reason: message.payload.reason,
      };
      if (
        message.payload.state === "suspended" &&
        ["emergencychord", "permissionlost"].includes(
          message.payload.reason ?? "",
        )
      ) {
        safetySuspensionRequested = true;
        if (!config.suspended) {
          void persistHelperSuspension().catch((error: unknown) =>
            console.error("Could not persist helper suspension", error),
          );
        }
      }
      publishRuntimeStatus();
      break;
    case "device":
      runtimeStatus = {
        ...runtimeStatus,
        controller:
          message.payload.state === "connected"
            ? { id: message.payload.id, name: message.payload.name }
            : null,
      };
      publishRuntimeStatus();
      break;
    case "permission":
      runtimeStatus = {
        ...runtimeStatus,
        accessibility: message.payload.accessibility,
      };
      publishRuntimeStatus();
      break;
    case "wheel":
      void overlay
        .update(
          {
            phase: message.payload.phase,
            sessionId: message.payload.sessionId,
            selectedIndex: message.payload.selectedIndex,
          },
          config,
        )
        .catch((error: unknown) =>
          console.error("Overlay update failed", error),
        );
      break;
    case "fault":
      runtimeStatus = {
        ...runtimeStatus,
        reason: message.payload.message,
      };
      publishRuntimeStatus();
      break;
    case "metrics":
      runtimeStatus = {
        ...runtimeStatus,
        metrics: {
          inputLoopHz: message.payload.inputLoopHz,
          processingP95Ms: message.payload.processingP95Ms,
        },
      };
      publishRuntimeStatus();
      break;
  }
}

function installIpcHandlers(): void {
  ipcMain.handle("config:get", () => config);
  ipcMain.handle("config:update", async (_event, candidate: unknown) =>
    updateSettings(appConfigSchema.parse(candidate)),
  );
  ipcMain.handle("runtime:get", () => runtimeStatus);
  ipcMain.handle("runtime:suspend", async (_event, suspended: boolean) =>
    setUserSuspended(suspended),
  );
  ipcMain.handle("system:open-accessibility", async () => {
    if (process.platform === "darwin") {
      await shell.openExternal(
        "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility",
      );
    }
  });
  ipcMain.handle("app:prepare-uninstall", prepareForUninstall);
  ipcMain.on("overlay:ack", (_event, sessionId: string) => {
    helper.acknowledgeOverlay(sessionId);
  });
  powerMonitor.on("suspend", () => {
    overlay.hide();
    try {
      helper.setSuspended(true, "sleep");
    } catch (error) {
      console.error("Could not prepare helper for sleep", error);
    }
  });
  powerMonitor.on("resume", () => {
    try {
      helper.setSuspended(config.suspended, "sleep_resume");
    } catch (error) {
      console.error("Could not restore helper after sleep", error);
    }
  });
}

async function prepareForUninstall(): Promise<void> {
  const userDataPath = app.getPath("userData");
  if (userDataPath.length < 10 || path.dirname(userDataPath) === userDataPath) {
    throw new Error("Refusing to remove an unsafe application data path");
  }
  if (app.getLoginItemSettings().openAtLogin) {
    if (process.platform === "win32") {
      app.setLoginItemSettings({
        openAtLogin: false,
        path: process.execPath,
        args: ["--hidden"],
        name: "com.vevarunsharma.prometheus-controller",
      });
    } else {
      app.setLoginItemSettings({ openAtLogin: false });
    }
  }
  await helper.stop();
  await rm(userDataPath, { recursive: true, force: true, maxRetries: 3 });
  shutdownComplete = true;
  setImmediate(() => app.quit());
}

function enqueueConfigOperation<T>(operation: () => Promise<T>): Promise<T> {
  const result = configUpdateQueue.then(operation);
  configUpdateQueue = result.then(
    () => undefined,
    () => undefined,
  );
  return result;
}

function updateSettings(candidate: AppConfig): Promise<AppConfig> {
  return enqueueConfigOperation(() =>
    commitConfig(
      appConfigSchema.parse({
        ...candidate,
        suspended: config.suspended,
      }),
    ),
  );
}

function setLaunchAtLogin(launchAtLogin: boolean): Promise<AppConfig> {
  return enqueueConfigOperation(() =>
    commitConfig({ ...config, launchAtLogin }),
  );
}

function setUserSuspended(suspended: boolean): Promise<AppConfig> {
  return enqueueConfigOperation(async () => {
    if (suspended) {
      return commitSafetySuspension(true);
    }
    const updated = await commitConfig({ ...config, suspended: false }, true);
    safetySuspensionRequested = false;
    return updated;
  });
}

async function commitConfig(
  candidate: AppConfig,
  allowSafetyResume = false,
): Promise<AppConfig> {
  const parsed = appConfigSchema.parse(candidate);
  const previous = config;
  await helper.applyConfig(parsed);
  try {
    const saved = await configStore.save(parsed);
    config =
      safetySuspensionRequested && !allowSafetyResume && !saved.suspended
        ? { ...saved, suspended: true }
        : saved;
    if (config.suspended !== saved.suspended) {
      helper.setDesiredConfig(config);
    }
  } catch (error) {
    if (safetySuspensionRequested) {
      const safePrevious = appConfigSchema.parse({
        ...previous,
        suspended: true,
      });
      helper.setDesiredConfig(safePrevious);
      config = safePrevious;
      trayRefresh?.();
      publishConfig();
      try {
        await helper.applyConfig(safePrevious);
      } catch (rollbackError) {
        console.error("Could not restore safety suspension", rollbackError);
      }
    } else {
      helper.setDesiredConfig(previous);
      try {
        await helper.applyConfig(previous);
      } catch (rollbackError) {
        console.error(
          "Could not restore the previous configuration",
          rollbackError,
        );
      }
    }
    throw error;
  }
  applyLoginItemSettings(config.launchAtLogin);
  trayRefresh?.();
  publishConfig();
  return config;
}

async function commitSafetySuspension(
  applyToHelper: boolean,
): Promise<AppConfig> {
  const candidate = appConfigSchema.parse({ ...config, suspended: true });
  if (applyToHelper) {
    await helper.applyConfig(candidate);
  } else {
    helper.setDesiredConfig(candidate);
  }
  config = candidate;
  trayRefresh?.();
  publishConfig();
  config = await configStore.save(candidate);
  return config;
}

async function persistHelperSuspension(): Promise<void> {
  if (helperSuspensionPending || config.suspended) {
    return;
  }
  helperSuspensionPending = true;
  try {
    await enqueueConfigOperation(() => commitSafetySuspension(false));
  } finally {
    helperSuspensionPending = false;
  }
}

function applyLoginItemSettings(openAtLogin: boolean): void {
  if (!app.isPackaged) {
    return;
  }
  if (app.getLoginItemSettings().openAtLogin === openAtLogin) {
    return;
  }
  if (process.platform === "win32") {
    app.setLoginItemSettings({
      openAtLogin,
      path: process.execPath,
      args: ["--hidden"],
      name: "com.vevarunsharma.prometheus-controller",
    });
  } else {
    app.setLoginItemSettings({ openAtLogin });
  }
}

function showSettings(): void {
  if (!settingsWindow || settingsWindow.isDestroyed()) {
    settingsWindow = createSettingsWindow();
    settingsWindow.on("closed", () => {
      settingsWindow = null;
    });
  } else {
    settingsWindow.show();
  }
}

function publishRuntimeStatus(): void {
  for (const window of BrowserWindow.getAllWindows()) {
    window.webContents.send("runtime:status", runtimeStatus);
  }
}

function configureUpdates(): void {
  if (!app.isPackaged || process.env.XBOX_PROMETHEUS_DRY_RUN === "1") {
    return;
  }
  if (!existsSync(path.join(process.resourcesPath, "app-update.yml"))) {
    return;
  }
  autoUpdater.autoInstallOnAppQuit = true;
  autoUpdater.on("error", (error) => console.error("Update failed", error));
  void autoUpdater
    .checkForUpdatesAndNotify()
    .catch((error: unknown) => console.error("Update check failed", error));
}

function handleFatalStartup(error: unknown): void {
  const message = error instanceof Error ? error.message : String(error);
  dialog.showErrorBox("Prometheus Controller could not start", message);
  app.exit(1);
}

function showOperationError(error: unknown): void {
  const message = error instanceof Error ? error.message : String(error);
  void dialog.showMessageBox({
    type: "error",
    title: "Operation failed",
    message,
  });
}

app.on("window-all-closed", () => {
  // The tray application and Rust helper continue running.
});

app.on("activate", showSettings);

app.on("before-quit", (event) => {
  if (shutdownComplete || shuttingDown) {
    return;
  }
  event.preventDefault();
  shuttingDown = true;
  void helper
    .stop()
    .catch((error: unknown) => console.error("Helper shutdown failed", error))
    .finally(() => {
      overlay.close();
      shutdownComplete = true;
      app.quit();
    });
});
