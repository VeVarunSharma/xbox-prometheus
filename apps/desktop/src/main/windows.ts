import path from "node:path";

import type { AppConfig } from "@xbox-prometheus/protocol";
import { BrowserWindow, screen } from "electron";

import type { WheelViewModel } from "../shared/api.js";

const OVERLAY_SIZE = 380;

export function createSettingsWindow(): BrowserWindow {
  const window = new BrowserWindow({
    width: 1_080,
    height: 760,
    minWidth: 880,
    minHeight: 620,
    show: false,
    title: "Prometheus Controller",
    backgroundColor: "#0b1020",
    webPreferences: secureWebPreferences(),
  });
  window.setMenuBarVisibility(false);
  void loadRenderer(window, "settings");
  window.once("ready-to-show", () => window.show());
  return window;
}

export class OverlayController {
  private window: BrowserWindow | null = null;

  async initialize(): Promise<void> {
    if (this.window && !this.window.isDestroyed()) {
      return;
    }

    const options: Electron.BrowserWindowConstructorOptions = {
      width: OVERLAY_SIZE,
      height: OVERLAY_SIZE,
      show: false,
      frame: false,
      transparent: true,
      focusable: false,
      skipTaskbar: true,
      alwaysOnTop: true,
      hasShadow: false,
      resizable: false,
      movable: false,
      fullscreenable: false,
      webPreferences: secureWebPreferences(),
    };
    if (process.platform === "darwin") {
      options.type = "panel";
    }

    const window = new BrowserWindow(options);
    window.setIgnoreMouseEvents(true, { forward: true });
    window.setAlwaysOnTop(true, "floating");
    if (process.platform === "darwin") {
      window.setVisibleOnAllWorkspaces(true, { visibleOnFullScreen: true });
    }
    await loadRenderer(window, "overlay");
    this.window = window;
  }

  async update(
    payload: {
      phase: "opening" | "active" | "selection" | "closed";
      sessionId: string;
      selectedIndex: number | null;
    },
    config: AppConfig,
  ): Promise<void> {
    await this.initialize();
    const window = this.window;
    if (!window || window.isDestroyed()) {
      return;
    }

    const profile =
      config.profiles.find(
        (candidate) => candidate.id === config.activeProfileId,
      ) ?? config.profiles[0];
    if (!profile) {
      throw new Error("Active profile is unavailable");
    }
    const event: WheelViewModel = {
      ...payload,
      entries: profile.wheel,
    };
    window.webContents.send("overlay:event", event);

    if (payload.phase === "closed") {
      window.hide();
      return;
    }

    if (payload.phase === "opening") {
      positionOverlay(window);
      window.showInactive();
    }
  }

  close(): void {
    this.window?.destroy();
    this.window = null;
  }

  hide(): void {
    this.window?.hide();
  }
}

function secureWebPreferences(): Electron.WebPreferences {
  return {
    preload: path.join(__dirname, "../preload/index.cjs"),
    contextIsolation: true,
    nodeIntegration: false,
    sandbox: true,
    spellcheck: false,
  };
}

async function loadRenderer(
  window: BrowserWindow,
  view: "settings" | "overlay",
): Promise<void> {
  const developmentUrl = process.env.VITE_DEV_SERVER_URL;
  if (developmentUrl) {
    const url = new URL(developmentUrl);
    url.searchParams.set("view", view);
    await window.loadURL(url.toString());
    return;
  }
  await window.loadFile(path.join(__dirname, "../renderer/index.html"), {
    query: { view },
  });
}

function positionOverlay(window: BrowserWindow): void {
  const cursor = screen.getCursorScreenPoint();
  const display = screen.getDisplayNearestPoint(cursor);
  const area = display.workArea;
  const desiredX = Math.round(cursor.x - OVERLAY_SIZE / 2);
  const desiredY = Math.round(cursor.y - OVERLAY_SIZE / 2);
  const x = Math.min(
    Math.max(desiredX, area.x),
    area.x + area.width - OVERLAY_SIZE,
  );
  const y = Math.min(
    Math.max(desiredY, area.y),
    area.y + area.height - OVERLAY_SIZE,
  );
  window.setBounds({ x, y, width: OVERLAY_SIZE, height: OVERLAY_SIZE }, false);
}
