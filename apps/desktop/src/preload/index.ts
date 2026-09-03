import { contextBridge, ipcRenderer } from "electron";

import type {
  PrometheusApi,
  RuntimeStatus,
  WheelViewModel,
} from "../shared/api.js";
import type { AppConfig } from "@xbox-prometheus/protocol";

const api: PrometheusApi = {
  platform: process.platform,
  getConfig: () => ipcRenderer.invoke("config:get") as Promise<AppConfig>,
  updateConfig: (config) =>
    ipcRenderer.invoke("config:update", config) as Promise<AppConfig>,
  getRuntimeStatus: () =>
    ipcRenderer.invoke("runtime:get") as Promise<RuntimeStatus>,
  setSuspended: (suspended) =>
    ipcRenderer.invoke("runtime:suspend", suspended) as Promise<AppConfig>,
  openAccessibilitySettings: () =>
    ipcRenderer.invoke("system:open-accessibility") as Promise<void>,
  prepareForUninstall: () =>
    ipcRenderer.invoke("app:prepare-uninstall") as Promise<void>,
  acknowledgeOverlay: (sessionId) => ipcRenderer.send("overlay:ack", sessionId),
  onConfigChanged: (callback) =>
    subscribe<AppConfig>("config:changed", callback),
  onRuntimeStatus: (callback) =>
    subscribe<RuntimeStatus>("runtime:status", callback),
  onWheel: (callback) => subscribe<WheelViewModel>("overlay:event", callback),
};

contextBridge.exposeInMainWorld("prometheus", api);

function subscribe<T>(
  channel: string,
  callback: (value: T) => void,
): () => void {
  const listener = (_event: Electron.IpcRendererEvent, value: T): void =>
    callback(value);
  ipcRenderer.on(channel, listener);
  return () => ipcRenderer.removeListener(channel, listener);
}
