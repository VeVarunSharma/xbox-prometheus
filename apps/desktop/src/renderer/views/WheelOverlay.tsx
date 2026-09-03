import { useEffect, useState } from "react";

import type { WheelViewModel } from "../../shared/api.js";

export function WheelOverlay() {
  const [wheel, setWheel] = useState<WheelViewModel | null>(null);

  useEffect(
    () =>
      window.prometheus.onWheel((event) => {
        if (event.phase === "closed") {
          setWheel(null);
          return;
        }
        setWheel(event);
        if (event.phase === "opening") {
          requestAnimationFrame(() =>
            window.prometheus.acknowledgeOverlay(event.sessionId),
          );
        }
      }),
    [],
  );

  if (!wheel) {
    return null;
  }

  return (
    <div className="overlay-stage" aria-hidden="true">
      <div className="wheel-ring">
        <div className="wheel-center">
          <span>LT</span>
          <small>Release to insert</small>
        </div>
        {wheel.entries.map((entry, index) => {
          const angle = -90 + index * 45;
          const radians = (angle * Math.PI) / 180;
          const x = 50 + Math.cos(radians) * 37;
          const y = 50 + Math.sin(radians) * 37;
          return (
            <div
              className={`wheel-segment ${
                wheel.selectedIndex === index ? "selected" : ""
              } ${entry.enabled ? "" : "disabled"}`}
              key={entry.id}
              style={{ left: `${x}%`, top: `${y}%` }}
            >
              <span>{index + 1}</span>
              <strong>{entry.label}</strong>
            </div>
          );
        })}
      </div>
    </div>
  );
}
