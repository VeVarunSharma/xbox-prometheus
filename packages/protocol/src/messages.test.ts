import { describe, expect, it } from "vitest";

import { clientMessageSchema, PROTOCOL_VERSION } from "./messages.js";

const simulatedInputMessage = {
  protocolVersion: PROTOCOL_VERSION,
  id: "6deaf080-ff76-466d-8f77-cddbe59a3df7",
  seq: 1,
  timestampMs: 100,
  type: "simulate_input",
  payload: {
    rightX: 0.25,
    rightY: -0.5,
    leftX: 0,
    leftY: 0,
    leftTrigger: 0,
    rightTrigger: 0.75,
    buttons: [],
  },
} as const;

describe("client protocol messages", () => {
  it("includes the analog right trigger in simulated input", () => {
    const parsed = clientMessageSchema.parse(simulatedInputMessage);

    expect(parsed.type).toBe("simulate_input");
    if (parsed.type === "simulate_input") {
      expect(parsed.payload.rightTrigger).toBe(0.75);
    }
  });

  it("requires the right trigger in simulated input", () => {
    const { rightTrigger: _rightTrigger, ...payload } =
      simulatedInputMessage.payload;

    expect(
      clientMessageSchema.safeParse({ ...simulatedInputMessage, payload })
        .success,
    ).toBe(false);
  });

  it("uses the same controller button names for simulated input", () => {
    expect(
      clientMessageSchema.safeParse({
        ...simulatedInputMessage,
        payload: {
          ...simulatedInputMessage.payload,
          buttons: ["right_trigger", "left_bumper", "dpad_up"],
        },
      }).success,
    ).toBe(true);
    expect(
      clientMessageSchema.safeParse({
        ...simulatedInputMessage,
        payload: {
          ...simulatedInputMessage.payload,
          buttons: ["left_trigger"],
        },
      }).success,
    ).toBe(false);
  });
});
