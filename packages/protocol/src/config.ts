import { z } from "zod";

const identifierSchema = z
  .string()
  .min(1)
  .max(128)
  .regex(/^[a-zA-Z0-9._-]+$/);

export const CONTROLLER_BUTTONS = [
  "a",
  "b",
  "x",
  "y",
  "left_bumper",
  "right_bumper",
  "right_trigger",
  "left_stick",
  "right_stick",
  "view",
  "menu",
  "dpad_up",
  "dpad_down",
  "dpad_left",
  "dpad_right",
] as const;

export const controllerButtonSchema = z.enum(CONTROLLER_BUTTONS);

export const NAMED_SHORTCUT_KEYS = [
  "alt",
  "backtick",
  "backspace",
  "command",
  "control",
  "ctrl",
  "delete",
  "down",
  "enter",
  "escape",
  "left",
  "meta",
  "option",
  "return",
  "right",
  "shift",
  "slash",
  "space",
  "tab",
  "up",
  "windows",
] as const;

const namedShortcutKeys = new Set<string>(NAMED_SHORTCUT_KEYS);

export const wheelTextSchema = z
  .string()
  .max(1024)
  .refine((value) => !/[\r\n\u0000]/u.test(value), {
    message: "Wheel text cannot contain line breaks or NUL characters",
  });

export const stickCalibrationSchema = z
  .object({
    centerX: z.number().min(-0.25).max(0.25).default(0),
    centerY: z.number().min(-0.25).max(0.25).default(0),
    deadZone: z.number().min(0).max(0.5).default(0.16),
    outerDeadZone: z.number().min(0).max(0.25).default(0.04),
    invertX: z.boolean().default(false),
    invertY: z.boolean().default(true),
  })
  .strict();

const keyNameSchema = z
  .string()
  .min(1)
  .max(32)
  .refine(
    (key) =>
      /^[a-z0-9]$/iu.test(key) || namedShortcutKeys.has(key.toLowerCase()),
    "Unsupported shortcut key",
  );

export const bindingActionSchema = z.discriminatedUnion("type", [
  z
    .object({
      type: z.literal("mouse_button"),
      button: z.enum(["left", "right", "middle"]),
    })
    .strict(),
  z
    .object({
      type: z.literal("key_chord"),
      keys: z.array(keyNameSchema).min(1).max(8),
      repeat: z.literal(false).default(false),
    })
    .strict(),
]);

export const bindingSchema = z
  .object({
    input: controllerButtonSchema,
    action: bindingActionSchema,
  })
  .strict();

export const wheelEntrySchema = z
  .object({
    id: identifierSchema,
    label: z.string().min(1).max(48),
    text: wheelTextSchema,
    enabled: z.boolean().default(true),
  })
  .strict();

export const profileSchema = z
  .object({
    id: identifierSchema,
    name: z.string().min(1).max(64),
    bindings: z.array(bindingSchema).max(32),
    wheel: z.array(wheelEntrySchema).length(8),
  })
  .strict()
  .superRefine((profile, context) => {
    const seen = new Set<string>();
    profile.bindings.forEach((binding, index) => {
      if (seen.has(binding.input)) {
        context.addIssue({
          code: "custom",
          message: "A controller button can have only one binding",
          path: ["bindings", index, "input"],
        });
      }
      seen.add(binding.input);
      if (binding.action.type === "key_chord") {
        const keys = new Set<string>();
        binding.action.keys.forEach((key, keyIndex) => {
          const normalized = key.toLowerCase();
          if (keys.has(normalized)) {
            context.addIssue({
              code: "custom",
              message: "A shortcut cannot contain the same key twice",
              path: ["bindings", index, "action", "keys", keyIndex],
            });
          }
          keys.add(normalized);
        });
      }
    });
  });

export const terminalTargetSchema = z
  .object({
    platform: z.enum(["darwin", "win32"]),
    id: z.string().min(1).max(260),
    label: z.string().min(1).max(80),
    enabled: z.boolean().default(true),
  })
  .strict();

const appConfigFields = {
  activeProfileId: identifierSchema,
  suspended: z.boolean(),
  launchAtLogin: z.boolean(),
  activeControllerId: z.string().max(256).nullable(),
  pointer: z
    .object({
      stick: stickCalibrationSchema,
      maxSpeedPixelsPerSecond: z.number().min(100).max(5000),
      accelerationExponent: z.number().min(1).max(3),
      updateRateHz: z.number().int().min(60).max(240),
    })
    .strict(),
  scroll: z
    .object({
      stick: stickCalibrationSchema,
      linesPerSecond: z.number().min(1).max(100),
    })
    .strict(),
  wheel: z
    .object({
      activationThreshold: z.number().min(0.2).max(1),
      releaseThreshold: z.number().min(0).max(0.9),
      selectionDeadZone: z.number().min(0.1).max(0.9),
      angularHysteresisDegrees: z.number().min(0).max(20),
      overlayAckTimeoutMs: z.number().int().min(50).max(1000),
    })
    .strict()
    .refine(
      (value) => value.releaseThreshold < value.activationThreshold,
      "Release threshold must be below activation threshold",
    ),
  terminalTargets: z.array(terminalTargetSchema).max(64),
  profiles: z.array(profileSchema).min(1).max(32),
};

const withValidActiveProfile = <
  T extends { activeProfileId: string; profiles: Profile[] },
>(
  config: T,
): boolean =>
  config.profiles.some((profile) => profile.id === config.activeProfileId);

export const appConfigV1Schema = z
  .object({
    schemaVersion: z.literal(1),
    ...appConfigFields,
  })
  .strict()
  .refine(withValidActiveProfile, "Active profile must exist");

export const appConfigSchema = z
  .object({
    schemaVersion: z.literal(2),
    ...appConfigFields,
  })
  .strict()
  .refine(withValidActiveProfile, "Active profile must exist");

export type AppConfig = z.infer<typeof appConfigSchema>;
export type AppConfigV1 = z.infer<typeof appConfigV1Schema>;
export type Binding = z.infer<typeof bindingSchema>;
export type ControllerButton = z.infer<typeof controllerButtonSchema>;
export type Profile = z.infer<typeof profileSchema>;
export type WheelEntry = z.infer<typeof wheelEntrySchema>;

const emptyWheel = (prefix: string): WheelEntry[] =>
  Array.from({ length: 8 }, (_, index) => ({
    id: `${prefix}-${index + 1}`,
    label: `Command ${index + 1}`,
    text: "",
    enabled: true,
  }));

export function createDefaultBindings(): Binding[] {
  return [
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
}

export function migrateConfigV1ToV2(candidate: unknown): AppConfig {
  const legacy = appConfigV1Schema.parse(candidate);

  return appConfigSchema.parse({
    ...legacy,
    schemaVersion: 2,
    profiles: legacy.profiles.map((profile) =>
      profile.id === "general" || profile.id === "copilot-cli"
        ? { ...profile, bindings: createDefaultBindings() }
        : profile,
    ),
  });
}

export function createDefaultConfig(): AppConfig {
  const defaultBindings = createDefaultBindings();
  const generalWheel = emptyWheel("general");
  const copilotWheel = [
    "Explain this error and propose the smallest safe fix: ",
    "Review these changes for correctness and regressions: ",
    "Write focused tests for this behavior: ",
    "Summarize the current implementation: ",
    "Refactor this without changing behavior: ",
    "Identify the root cause before editing code: ",
    "Document the important tradeoffs: ",
    "Check this for security and privacy risks: ",
  ].map((text, index) => ({
    id: `copilot-${index + 1}`,
    label: [
      "Explain error",
      "Review changes",
      "Write tests",
      "Summarize",
      "Refactor",
      "Find root cause",
      "Document",
      "Security check",
    ][index]!,
    text,
    enabled: true,
  }));

  return appConfigSchema.parse({
    schemaVersion: 2,
    activeProfileId: "general",
    suspended: false,
    launchAtLogin: false,
    activeControllerId: null,
    pointer: {
      stick: {
        centerX: 0,
        centerY: 0,
        deadZone: 0.16,
        outerDeadZone: 0.04,
        invertX: false,
        invertY: true,
      },
      maxSpeedPixelsPerSecond: 1600,
      accelerationExponent: 1.7,
      updateRateHz: 120,
    },
    scroll: {
      stick: {
        centerX: 0,
        centerY: 0,
        deadZone: 0.2,
        outerDeadZone: 0.04,
        invertX: false,
        invertY: true,
      },
      linesPerSecond: 18,
    },
    wheel: {
      activationThreshold: 0.65,
      releaseThreshold: 0.45,
      selectionDeadZone: 0.55,
      angularHysteresisDegrees: 6,
      overlayAckTimeoutMs: 150,
    },
    terminalTargets: [
      {
        platform: "darwin",
        id: "com.apple.Terminal",
        label: "Terminal",
        enabled: true,
      },
      {
        platform: "darwin",
        id: "com.googlecode.iterm2",
        label: "iTerm2",
        enabled: true,
      },
      {
        platform: "win32",
        id: "WindowsTerminal.exe",
        label: "Windows Terminal",
        enabled: true,
      },
    ],
    profiles: [
      {
        id: "general",
        name: "General",
        bindings: defaultBindings,
        wheel: generalWheel,
      },
      {
        id: "copilot-cli",
        name: "Copilot CLI",
        bindings: defaultBindings,
        wheel: copilotWheel,
      },
    ],
  });
}
