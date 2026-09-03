import { readFileSync } from "node:fs";

import { describe, expect, it } from "vitest";

import {
  appConfigSchema,
  appConfigV1Schema,
  CONTROLLER_BUTTONS,
  controllerButtonSchema,
  createDefaultConfig,
  migrateConfigV1ToV2,
  NAMED_SHORTCUT_KEYS,
  wheelTextSchema,
} from "./config.js";

type ConfigJsonSchema = {
  $defs: {
    binding: {
      properties: {
        input: { enum: string[] };
        action: {
          oneOf: Array<{
            properties: {
              keys?: { items: { $ref: string } };
              repeat?: { const: boolean };
            };
          }>;
        };
      };
    };
    shortcutKey: { pattern: string };
  };
};

const configJsonSchema = JSON.parse(
  readFileSync(
    new URL("../schema/config.schema.json", import.meta.url),
    "utf8",
  ),
) as ConfigJsonSchema;

describe("application configuration", () => {
  it("provides a valid default configuration", () => {
    expect(appConfigSchema.parse(createDefaultConfig())).toEqual(
      createDefaultConfig(),
    );
  });

  it("parses legacy v1 configuration explicitly and migrates it to v2", () => {
    const legacy = {
      ...createDefaultConfig(),
      schemaVersion: 1 as const,
    };

    expect(appConfigV1Schema.parse(legacy)).toEqual(legacy);
    expect(migrateConfigV1ToV2(legacy).schemaVersion).toBe(2);
    expect(appConfigSchema.safeParse(legacy).success).toBe(false);
  });

  it("provides the exact bindings for both starter profiles", () => {
    const expectedBindings = [
      {
        input: "right_trigger",
        action: { type: "mouse_button", button: "left" },
      },
      {
        input: "right_bumper",
        action: { type: "mouse_button", button: "right" },
      },
      {
        input: "a",
        action: { type: "mouse_button", button: "left" },
      },
      {
        input: "b",
        action: { type: "key_chord", keys: ["escape"], repeat: false },
      },
      {
        input: "y",
        action: { type: "key_chord", keys: ["slash"], repeat: false },
      },
      {
        input: "x",
        action: { type: "key_chord", keys: ["meta"], repeat: false },
      },
      {
        input: "left_bumper",
        action: { type: "key_chord", keys: ["tab"], repeat: false },
      },
      {
        input: "view",
        action: {
          type: "key_chord",
          keys: ["control", "shift", "backtick"],
          repeat: false,
        },
      },
      {
        input: "dpad_up",
        action: { type: "key_chord", keys: ["up"], repeat: false },
      },
      {
        input: "dpad_down",
        action: { type: "key_chord", keys: ["down"], repeat: false },
      },
      {
        input: "dpad_left",
        action: { type: "key_chord", keys: ["left"], repeat: false },
      },
      {
        input: "dpad_right",
        action: { type: "key_chord", keys: ["right"], repeat: false },
      },
    ];

    for (const profile of createDefaultConfig().profiles) {
      expect(profile.bindings).toEqual(expectedBindings);
      expect(profile.bindings.some(({ input }) => input === "menu")).toBe(
        false,
      );
    }
  });

  it("requires the active profile to exist", () => {
    const config = createDefaultConfig();
    expect(() =>
      appConfigSchema.parse({ ...config, activeProfileId: "missing" }),
    ).toThrow(/Active profile/);
  });

  it.each(["echo test\n", "echo test\r", "test\u0000value"])(
    "rejects wheel text that could submit or truncate input",
    (text) => {
      expect(() => wheelTextSchema.parse(text)).toThrow();
    },
  );

  it("rejects duplicate button mappings", () => {
    const config = createDefaultConfig();
    config.profiles[0]!.bindings.push(config.profiles[0]!.bindings[0]!);
    expect(() => appConfigSchema.parse(config)).toThrow(/only one binding/);
  });

  it("allows right trigger bindings while keeping left trigger reserved", () => {
    expect(controllerButtonSchema.parse("right_trigger")).toBe("right_trigger");
    expect(controllerButtonSchema.safeParse("left_trigger").success).toBe(
      false,
    );
  });

  it("keeps controller inputs and shortcut keys aligned with JSON schema", () => {
    expect(configJsonSchema.$defs.binding.properties.input.enum).toEqual([
      ...CONTROLLER_BUTTONS,
    ]);

    const shortcutPattern = new RegExp(
      configJsonSchema.$defs.shortcutKey.pattern,
      "u",
    );
    for (const key of [...NAMED_SHORTCUT_KEYS, "Control", "a", "Z", "0", "9"]) {
      expect(shortcutPattern.test(key), key).toBe(true);
    }
    expect(shortcutPattern.test("volume_up")).toBe(false);

    const chordSchema =
      configJsonSchema.$defs.binding.properties.action.oneOf[1]!;
    expect(chordSchema.properties.keys?.items.$ref).toBe("#/$defs/shortcutKey");
    expect(chordSchema.properties.repeat).toEqual({ const: false });
  });

  it("rejects unsupported shortcut keys", () => {
    const config = createDefaultConfig();
    config.profiles[0]!.bindings = [
      {
        input: "x",
        action: {
          type: "key_chord",
          keys: ["volume_up"],
          repeat: false,
        },
      },
    ];
    expect(() => appConfigSchema.parse(config)).toThrow(/Unsupported shortcut/);
  });

  it.each(["backtick", "slash"])("accepts the named %s shortcut key", (key) => {
    const config = createDefaultConfig();
    config.profiles[0]!.bindings = [
      {
        input: "x",
        action: { type: "key_chord", keys: [key], repeat: false },
      },
    ];
    expect(appConfigSchema.parse(config).profiles[0]!.bindings).toEqual(
      config.profiles[0]!.bindings,
    );
  });

  it("rejects duplicate keys in one shortcut", () => {
    const config = createDefaultConfig();
    config.profiles[0]!.bindings = [
      {
        input: "x",
        action: {
          type: "key_chord",
          keys: ["control", "Control"],
          repeat: false,
        },
      },
    ];
    expect(() => appConfigSchema.parse(config)).toThrow(/same key twice/);
  });
});
