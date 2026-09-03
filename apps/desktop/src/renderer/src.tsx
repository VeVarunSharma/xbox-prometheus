import { createRoot } from "react-dom/client";

import { SettingsApp } from "./views/SettingsApp.js";
import { WheelOverlay } from "./views/WheelOverlay.js";
import "./styles.css";

const container = document.getElementById("root");
if (!container) {
  throw new Error("Renderer root element is missing");
}

const view = new URLSearchParams(window.location.search).get("view");
document.body.dataset.view = view === "overlay" ? "overlay" : "settings";
createRoot(container).render(
  view === "overlay" ? <WheelOverlay /> : <SettingsApp />,
);
