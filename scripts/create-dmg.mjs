import { cp, mkdtemp, readFile, rm, symlink } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const scriptDirectory = path.dirname(fileURLToPath(import.meta.url));
const repositoryRoot = path.resolve(scriptDirectory, "..");
const releaseDirectory = path.join(repositoryRoot, "release");
const desktopPackage = JSON.parse(
  await readFile(
    path.join(repositoryRoot, "apps", "desktop", "package.json"),
    "utf8",
  ),
);
const appName = "Prometheus Controller.app";
const sourceApp = path.join(releaseDirectory, "mac-universal", appName);
const destination = path.join(
  releaseDirectory,
  `Prometheus-Controller-${desktopPackage.version}-mac-universal.dmg`,
);
const stagingDirectory = await mkdtemp(
  path.join(os.tmpdir(), "prometheus-controller-dmg-"),
);

try {
  await cp(sourceApp, path.join(stagingDirectory, appName), {
    recursive: true,
    preserveTimestamps: true,
  });
  await symlink("/Applications", path.join(stagingDirectory, "Applications"));
  run("hdiutil", [
    "create",
    "-volname",
    "Prometheus Controller",
    "-srcfolder",
    stagingDirectory,
    "-format",
    "UDZO",
    "-ov",
    destination,
  ]);
  if (
    process.env.APPLE_API_KEY &&
    process.env.APPLE_API_KEY_ID &&
    process.env.APPLE_API_ISSUER
  ) {
    run("xcrun", [
      "notarytool",
      "submit",
      destination,
      "--key",
      process.env.APPLE_API_KEY,
      "--key-id",
      process.env.APPLE_API_KEY_ID,
      "--issuer",
      process.env.APPLE_API_ISSUER,
      "--wait",
    ]);
    run("xcrun", ["stapler", "staple", destination]);
  }
  console.log(`Created ${destination}`);
} finally {
  await rm(stagingDirectory, { recursive: true, force: true });
}

function run(command, arguments_) {
  const result = spawnSync(command, arguments_, {
    cwd: repositoryRoot,
    stdio: "inherit",
  });
  if (result.error) {
    throw result.error;
  }
  if (result.status !== 0) {
    throw new Error(
      `${command} ${arguments_.join(" ")} exited with ${String(result.status)}`,
    );
  }
}
