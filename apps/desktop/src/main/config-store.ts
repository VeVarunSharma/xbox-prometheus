import { randomUUID } from "node:crypto";
import { mkdir, readFile, rename, unlink, writeFile } from "node:fs/promises";
import path from "node:path";

import {
  type AppConfig,
  appConfigSchema,
  createDefaultConfig,
  migrateConfigV1ToV2,
} from "@xbox-prometheus/protocol";

export type ConfigMigration = {
  fromSchemaVersion: 1;
  toSchemaVersion: 2;
  sourcePath: string;
  destinationPath: string;
};

export type ConfigLoadResult = {
  config: AppConfig;
  recoveredFrom: string | null;
  migration: ConfigMigration | null;
};

export class ConfigStore {
  readonly filePath: string;
  readonly legacyFilePath: string;

  constructor(userDataPath: string) {
    this.filePath = path.join(userDataPath, "config-v2.json");
    this.legacyFilePath = path.join(userDataPath, "config-v1.json");
  }

  async load(): Promise<ConfigLoadResult> {
    const currentContents = await readOptionalFile(this.filePath);
    if (currentContents !== null) {
      try {
        return {
          config: appConfigSchema.parse(JSON.parse(currentContents)),
          recoveredFrom: null,
          migration: null,
        };
      } catch {
        return this.recoverInvalidConfig(this.filePath);
      }
    }

    const legacyContents = await readOptionalFile(this.legacyFilePath);
    if (legacyContents === null) {
      const config = createDefaultConfig();
      await this.save(config);
      return { config, recoveredFrom: null, migration: null };
    }

    let config: AppConfig;
    try {
      config = migrateConfigV1ToV2(JSON.parse(legacyContents));
    } catch {
      return this.recoverInvalidConfig(this.legacyFilePath);
    }

    await this.save(config);
    return {
      config,
      recoveredFrom: null,
      migration: {
        fromSchemaVersion: 1,
        toSchemaVersion: 2,
        sourcePath: this.legacyFilePath,
        destinationPath: this.filePath,
      },
    };
  }

  async save(candidate: AppConfig): Promise<AppConfig> {
    const config = appConfigSchema.parse(candidate);
    const directory = path.dirname(this.filePath);
    const temporaryPath = path.join(
      directory,
      `.config-v2.${process.pid}.${randomUUID()}.tmp`,
    );
    await mkdir(directory, { recursive: true });

    try {
      await writeFile(temporaryPath, `${JSON.stringify(config, null, 2)}\n`, {
        encoding: "utf8",
        mode: 0o600,
      });
      await rename(temporaryPath, this.filePath);
      return config;
    } catch (error) {
      await removeTemporaryFile(temporaryPath);
      throw error;
    }
  }

  private async recoverInvalidConfig(
    invalidPath: string,
  ): Promise<ConfigLoadResult> {
    const backupPath = `${invalidPath}.invalid-${Date.now()}`;
    await rename(invalidPath, backupPath);
    const config = createDefaultConfig();
    await this.save(config);
    return { config, recoveredFrom: backupPath, migration: null };
  }
}

async function readOptionalFile(filePath: string): Promise<string | null> {
  try {
    return await readFile(filePath, "utf8");
  } catch (error) {
    if (isNodeError(error) && error.code === "ENOENT") {
      return null;
    }
    throw error;
  }
}

async function removeTemporaryFile(filePath: string): Promise<void> {
  try {
    await unlink(filePath);
  } catch (error) {
    if (!isNodeError(error) || error.code !== "ENOENT") {
      throw error;
    }
  }
}

function isNodeError(error: unknown): error is NodeJS.ErrnoException {
  return error instanceof Error && "code" in error;
}
