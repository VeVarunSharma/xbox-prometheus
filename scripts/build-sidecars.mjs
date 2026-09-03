import { copyFile, mkdir, readdir } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import process from "node:process";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const scriptDirectory = path.dirname(fileURLToPath(import.meta.url));
const repositoryRoot = path.resolve(scriptDirectory, "..");
const desktopRoot = path.join(repositoryRoot, "apps", "desktop");
const cargoTargetDirectory =
  process.env.CARGO_TARGET_DIR ??
  path.join(os.homedir(), ".cache", "xbox-prometheus", "cargo-target");
const options = parseOptions(process.argv.slice(2));
const rustup = process.env.RUSTUP ?? "rustup";
const rustToolchain = process.env.RUSTUP_TOOLCHAIN ?? "stable";
const rustupDirectory = path.isAbsolute(rustup) ? path.dirname(rustup) : null;

const targets =
  options.platform === "mac"
    ? options.arch === "universal"
      ? [
          ["aarch64-apple-darwin", "arm64"],
          ["x86_64-apple-darwin", "x64"],
        ]
      : options.arch === "x64"
        ? [["x86_64-apple-darwin", "x64"]]
        : [["aarch64-apple-darwin", "arm64"]]
    : [["x86_64-pc-windows-msvc", "x64"]];

for (const [target, architecture] of targets) {
  ensureTarget(target);
  run(rustup, [
    "run",
    rustToolchain,
    "cargo",
    "build",
    "-p",
    "controller-helper",
    "--release",
    "--no-default-features",
    "--features",
    "sdl-bundled",
    "--target",
    target,
  ]);

  const extension = options.platform === "win" ? ".exe" : "";
  const source = path.join(
    cargoTargetDirectory,
    target,
    "release",
    `controller-helper${extension}`,
  );
  const platformDirectory =
    options.platform === "mac"
      ? `macos-${architecture}`
      : `win-${architecture}`;
  const destinationDirectory = path.join(
    desktopRoot,
    "build",
    "sidecar",
    platformDirectory,
  );
  const destination = path.join(
    destinationDirectory,
    `controller-helper${extension}`,
  );
  await mkdir(destinationDirectory, { recursive: true });
  await copyFile(source, destination);

  if (options.platform === "mac") {
    const library = await findFile(
      path.join(cargoTargetDirectory, target, "release", "build"),
      "libSDL3.0.dylib",
    );
    await copyFile(library, path.join(destinationDirectory, "libSDL3.0.dylib"));
    run("install_name_tool", [
      "-change",
      "@rpath/libSDL3.0.dylib",
      "@loader_path/libSDL3.0.dylib",
      destination,
    ]);
  } else {
    const library = await findFile(
      path.join(cargoTargetDirectory, target, "release", "build"),
      "SDL3.dll",
    );
    await copyFile(library, path.join(destinationDirectory, "SDL3.dll"));
  }
  console.log(`Staged ${target} helper at ${destination}`);
}

function ensureTarget(target) {
  run(rustup, ["target", "add", target, "--toolchain", rustToolchain]);
}

function run(command, arguments_) {
  const result = spawnSync(command, arguments_, {
    cwd: repositoryRoot,
    env: {
      ...process.env,
      CARGO_TARGET_DIR: cargoTargetDirectory,
      MACOSX_DEPLOYMENT_TARGET: "15.0",
      PATH: rustupDirectory
        ? `${rustupDirectory}${path.delimiter}${process.env.PATH ?? ""}`
        : process.env.PATH,
    },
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

function parseOptions(arguments_) {
  const values = Object.fromEntries(
    arguments_.map((argument) => {
      const [key, value] = argument.replace(/^--/u, "").split("=", 2);
      return [key, value];
    }),
  );
  const platform =
    values.platform ?? (process.platform === "win32" ? "win" : "mac");
  const arch = values.arch ?? (process.arch === "x64" ? "x64" : "arm64");
  if (!["mac", "win"].includes(platform)) {
    throw new Error(`Unsupported sidecar platform: ${platform}`);
  }
  if (!["arm64", "x64", "universal"].includes(arch)) {
    throw new Error(`Unsupported sidecar architecture: ${arch}`);
  }
  if (platform === "win" && arch !== "x64") {
    throw new Error("The first Windows release supports x64 only");
  }
  return { platform, arch };
}

async function findFile(directory, fileName) {
  const entries = await readdir(directory, { withFileTypes: true });
  for (const entry of entries) {
    const candidate = path.join(directory, entry.name);
    if (entry.isDirectory()) {
      try {
        return await findFile(candidate, fileName);
      } catch (error) {
        if (
          !(error instanceof Error) ||
          !error.message.startsWith("Could not find")
        ) {
          throw error;
        }
      }
    } else if (entry.name === fileName) {
      return candidate;
    }
  }
  throw new Error(`Could not find ${fileName} under ${directory}`);
}
