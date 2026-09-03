import { Buffer } from "node:buffer";

import { Menu, Tray, nativeImage } from "electron";

export type TrayActions = {
  showSettings(): void;
  setSuspended(suspended: boolean): void;
  setLaunchAtLogin(enabled: boolean): void;
  quit(): void;
};

export function createApplicationTray(
  getState: () => { suspended: boolean; launchAtLogin: boolean },
  actions: TrayActions,
): { tray: Tray; refresh(): void } {
  const image = trayImage();
  const tray = new Tray(image);
  tray.setToolTip("Prometheus Controller");

  const refresh = (): void => {
    const state = getState();
    tray.setContextMenu(
      Menu.buildFromTemplate([
        {
          label: "Open Settings",
          click: actions.showSettings,
        },
        { type: "separator" },
        {
          label: state.suspended
            ? "Resume Controller Input"
            : "Suspend Controller Input",
          click: () => actions.setSuspended(!state.suspended),
        },
        {
          label: "Launch at Login",
          type: "checkbox",
          checked: state.launchAtLogin,
          click: (item) => actions.setLaunchAtLogin(item.checked),
        },
        { type: "separator" },
        {
          label: "Quit",
          click: actions.quit,
        },
      ]),
    );
  };
  tray.on("click", actions.showSettings);
  refresh();
  return { tray, refresh };
}

function trayImage(): Electron.NativeImage {
  const svg = `
    <svg xmlns="http://www.w3.org/2000/svg" width="22" height="22" viewBox="0 0 22 22">
      <path fill="white" d="M6.1 6.1C7.4 5.3 9 5 11 5s3.6.3 4.9 1.1c1.7 1 3.4 5.2 3.1 7.9-.2 1.8-1.2 3-2.5 3-1 0-1.7-.8-2.7-2l-1.2-1.4H9.4L8.2 15c-1 1.2-1.7 2-2.7 2-1.3 0-2.3-1.2-2.5-3-.3-2.7 1.4-6.9 3.1-7.9ZM7 8.5v1.7H5.3v1.6H7v1.7h1.6v-1.7h1.7v-1.6H8.6V8.5H7Zm7.4.2a1 1 0 1 0 0 2 1 1 0 0 0 0-2Zm2 2.4a1 1 0 1 0 0 2 1 1 0 0 0 0-2Z"/>
    </svg>`;
  const dataUrl = `data:image/svg+xml;base64,${Buffer.from(svg).toString("base64")}`;
  const image = nativeImage.createFromDataURL(dataUrl);
  image.setTemplateImage(true);
  return image;
}
