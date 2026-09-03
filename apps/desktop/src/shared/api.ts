import type { AppConfig } from "@xbox-prometheus/protocol";

export type RuntimeStatus = {
  helper: "starting" | "ready" | "suspended" | "degraded" | "stopped";
  reason: string | null;
  controller: {
    id: string;
    name: string;
  } | null;
  accessibility: "granted" | "denied" | "not_required" | "unknown";
  metrics: {
    inputLoopHz: number;
    processingP95Ms: number;
  } | null;
};

export type WheelViewModel = {
  phase: "opening" | "active" | "selection" | "closed";
  sessionId: string;
  selectedIndex: number | null;
  entries: AppConfig["profiles"][number]["wheel"];
};

export interface PrometheusApi {
  platform: NodeJS.Platform;
  getConfig(): Promise<AppConfig>;
  updateConfig(config: AppConfig): Promise<AppConfig>;
  getRuntimeStatus(): Promise<RuntimeStatus>;
  setSuspended(suspended: boolean): Promise<AppConfig>;
  openAccessibilitySettings(): Promise<void>;
  prepareForUninstall(): Promise<void>;
  acknowledgeOverlay(sessionId: string): void;
  onConfigChanged(callback: (config: AppConfig) => void): () => void;
  onRuntimeStatus(callback: (status: RuntimeStatus) => void): () => void;
  onWheel(callback: (event: WheelViewModel) => void): () => void;
}
