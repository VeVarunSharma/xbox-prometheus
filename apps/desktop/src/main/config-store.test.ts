import {
  mkdir,
  mkdtemp,
  readFile,
  readdir,
  rm,
  writeFile,
} from "node:fs/promises";
import path from "node:path";

import { afterEach, describe, expect, it } from "vitest";
import {
  type AppConfigV1,
  appConfigV1Schema,
  createDefaultBindings,
  createDefaultConfig,
} from "@xbox-prometheus/protocol";

import { ConfigStore } from "./config-store.js";

const temporaryDirectories: string[] = [];

afterEach(async () => {
  await Promise.all(
    temporaryDirectories
      .splice(0)
      .map((directory) => rm(directory, { recursive: true, force: true })),
  );
});

describe("ConfigStore", () => {
  it("creates and reloads a fresh v2 configuration atomically", async () => {
    const directory = await createTemporaryDirectory();
    const store = new ConfigStore(directory);
    const first = await store.load();
    const second = await store.load();

    expect(first).toEqual({
      config: createDefaultConfig(),
      recoveredFrom: null,
      migration: null,
    });
    expect(first.config.schemaVersion).toBe(2);
    expect(second).toEqual(first);
    expect(JSON.parse(await readFile(store.filePath, "utf8"))).toEqual(
      first.config,
    );
    expect(await temporaryConfigFiles(directory)).toEqual([]);
  });

  it("migrates v1 while changing only starter bindings and schema version", async () => {
    const directory = await createTemporaryDirectory();
    const store = new ConfigStore(directory);
    const legacy = createCustomizedLegacyConfig();
    const customProfile = structuredClone(legacy.profiles[2]);
    const starterProfiles = structuredClone(legacy.profiles.slice(0, 2));
    const {
      schemaVersion: _legacyVersion,
      profiles: _legacyProfiles,
      ...legacySettings
    } = legacy;
    await writeFile(
      store.legacyFilePath,
      `${JSON.stringify(legacy, null, 2)}\n`,
      "utf8",
    );

    const result = await store.load();
    const {
      schemaVersion,
      profiles: migratedProfiles,
      ...migratedSettings
    } = result.config;

    expect(result.recoveredFrom).toBeNull();
    expect(result.migration).toEqual({
      fromSchemaVersion: 1,
      toSchemaVersion: 2,
      sourcePath: store.legacyFilePath,
      destinationPath: store.filePath,
    });
    expect(schemaVersion).toBe(2);
    expect(migratedSettings).toEqual(legacySettings);
    expect(migratedProfiles[0]).toEqual({
      ...starterProfiles[0],
      bindings: createDefaultBindings(),
    });
    expect(migratedProfiles[1]).toEqual({
      ...starterProfiles[1],
      bindings: createDefaultBindings(),
    });
    expect(migratedProfiles[2]).toEqual(customProfile);
    expect(migratedProfiles.map(({ wheel }) => wheel)).toEqual(
      legacy.profiles.map(({ wheel }) => wheel),
    );
  });

  it("loads an existing v2 configuration without changing it", async () => {
    const directory = await createTemporaryDirectory();
    const store = new ConfigStore(directory);
    const config = createDefaultConfig();
    config.suspended = true;
    config.profiles[0]!.name = "My General";
    config.profiles[0]!.wheel[0]!.text = "preserve this";
    await store.save(config);

    const result = await store.load();

    expect(result).toEqual({
      config,
      recoveredFrom: null,
      migration: null,
    });
  });

  it("backs up malformed v1 configuration before recovering", async () => {
    const directory = await createTemporaryDirectory();
    const store = new ConfigStore(directory);
    await writeFile(store.legacyFilePath, "{not-json", "utf8");

    const result = await store.load();

    expect(result.config).toEqual(createDefaultConfig());
    expect(result.migration).toBeNull();
    expect(result.recoveredFrom).toMatch(/config-v1\.json\.invalid-/);
    expect(await readFile(result.recoveredFrom!, "utf8")).toBe("{not-json");
    expect(JSON.parse(await readFile(store.filePath, "utf8"))).toEqual(
      createDefaultConfig(),
    );
  });

  it("persists migration atomically and does not migrate the legacy file twice", async () => {
    const directory = await createTemporaryDirectory();
    const firstStore = new ConfigStore(directory);
    const legacy = createCustomizedLegacyConfig();
    await writeFile(firstStore.legacyFilePath, JSON.stringify(legacy), "utf8");

    const first = await firstStore.load();
    const persisted = JSON.parse(await readFile(firstStore.filePath, "utf8"));
    expect(persisted).toEqual(first.config);
    expect(first.migration).not.toBeNull();
    expect(await temporaryConfigFiles(directory)).toEqual([]);

    const changedLegacy = { ...legacy, suspended: !legacy.suspended };
    await writeFile(
      firstStore.legacyFilePath,
      JSON.stringify(changedLegacy),
      "utf8",
    );
    const second = await new ConfigStore(directory).load();

    expect(second.config).toEqual(first.config);
    expect(second.migration).toBeNull();
    expect(second.recoveredFrom).toBeNull();
  });
});

function createCustomizedLegacyConfig(): AppConfigV1 {
  const current = createDefaultConfig();
  const customWheel = current.profiles[0]!.wheel.map((entry, index) => ({
    ...entry,
    id: `custom-${index + 1}`,
    label: `Custom ${index + 1}`,
    text: `custom command ${index + 1}`,
  }));

  return appConfigV1Schema.parse({
    ...current,
    schemaVersion: 1,
    activeProfileId: "my-profile",
    suspended: true,
    launchAtLogin: true,
    activeControllerId: "controller-42",
    pointer: {
      stick: {
        centerX: 0.1,
        centerY: -0.1,
        deadZone: 0.22,
        outerDeadZone: 0.08,
        invertX: true,
        invertY: false,
      },
      maxSpeedPixelsPerSecond: 2345,
      accelerationExponent: 2.2,
      updateRateHz: 144,
    },
    scroll: {
      stick: {
        centerX: -0.05,
        centerY: 0.05,
        deadZone: 0.3,
        outerDeadZone: 0.1,
        invertX: true,
        invertY: false,
      },
      linesPerSecond: 33,
    },
    wheel: {
      activationThreshold: 0.8,
      releaseThreshold: 0.3,
      selectionDeadZone: 0.4,
      angularHysteresisDegrees: 9,
      overlayAckTimeoutMs: 321,
    },
    terminalTargets: [
      {
        platform: "darwin",
        id: "dev.custom.Terminal",
        label: "Custom Terminal",
        enabled: false,
      },
    ],
    profiles: [
      {
        ...current.profiles[0],
        name: "Renamed General",
        bindings: [],
        wheel: current.profiles[0]!.wheel.map((entry, index) => ({
          ...entry,
          text: `general preserved ${index + 1}`,
        })),
      },
      {
        ...current.profiles[1],
        name: "Renamed Copilot",
        bindings: [],
        wheel: current.profiles[1]!.wheel.map((entry, index) => ({
          ...entry,
          label: `Preserved ${index + 1}`,
        })),
      },
      {
        id: "my-profile",
        name: "My Custom Profile",
        bindings: [
          {
            input: "menu",
            action: {
              type: "key_chord",
              keys: ["control", "x"],
              repeat: false,
            },
          },
        ],
        wheel: customWheel,
      },
    ],
  });
}

async function createTemporaryDirectory(): Promise<string> {
  const testRoot = path.join(process.cwd(), ".config-store-tests");
  await mkdir(testRoot, { recursive: true });
  const directory = await mkdtemp(path.join(testRoot, "case-"));
  temporaryDirectories.push(directory);
  return directory;
}

async function temporaryConfigFiles(directory: string): Promise<string[]> {
  return (await readdir(directory)).filter(
    (fileName) =>
      fileName.startsWith(".config-v2") && fileName.endsWith(".tmp"),
  );
}
