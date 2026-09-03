import { spawn, spawnSync } from "node:child_process";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";

const scriptDirectory = path.dirname(fileURLToPath(import.meta.url));
const repositoryRoot = path.resolve(scriptDirectory, "..");
const desktopRoot = path.join(repositoryRoot, "apps", "desktop");
const developmentUrl = "http://127.0.0.1:5173";
const children = new Set();
let shuttingDown = false;

run("cargo", ["build", "-p", "controller-helper"], repositoryRoot);
run("pnpm", ["--filter", "@xbox-prometheus/protocol", "build"], repositoryRoot);
run("pnpm", ["build:main"], desktopRoot);
run("pnpm", ["build:preload"], desktopRoot);

const vite = start(
  "pnpm",
  [
    "exec",
    "vite",
    "--config",
    "vite.renderer.config.ts",
    "--host",
    "127.0.0.1",
    "--port",
    "5173",
    "--strictPort",
  ],
  desktopRoot,
);

await waitForServer(developmentUrl, vite);

const electron = start("pnpm", ["exec", "electron", "."], desktopRoot, {
  VITE_DEV_SERVER_URL: developmentUrl,
});

electron.once("exit", (code, signal) => {
  if (!shuttingDown) {
    shutdown(code ?? (signal ? 1 : 0));
  }
});
vite.once("exit", (code, signal) => {
  if (!shuttingDown) {
    console.error(
      `Vite exited unexpectedly (${String(code ?? signal ?? "unknown")})`,
    );
    shutdown(code ?? 1);
  }
});

process.on("SIGINT", () => shutdown(0));
process.on("SIGTERM", () => shutdown(0));

function run(command, arguments_, cwd) {
  const result = spawnSync(command, arguments_, {
    cwd,
    env: process.env,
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

function start(command, arguments_, cwd, environment = {}) {
  const child = spawn(command, arguments_, {
    cwd,
    env: { ...process.env, ...environment },
    stdio: "inherit",
  });
  children.add(child);
  child.once("exit", () => children.delete(child));
  child.once("error", (error) => {
    console.error(`${command} failed to start`, error);
    shutdown(1);
  });
  return child;
}

async function waitForServer(url, child) {
  const deadline = Date.now() + 15_000;
  while (Date.now() < deadline) {
    if (child.exitCode !== null) {
      throw new Error("Vite exited before its development server was ready");
    }
    try {
      const response = await fetch(url);
      if (response.ok) {
        return;
      }
    } catch {
      // Vite is still starting.
    }
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  throw new Error("Timed out waiting for the Vite development server");
}

function shutdown(exitCode) {
  if (shuttingDown) {
    return;
  }
  shuttingDown = true;
  for (const child of children) {
    child.kill("SIGTERM");
  }
  setTimeout(() => {
    for (const child of children) {
      child.kill("SIGKILL");
    }
    process.exit(exitCode);
  }, 2_000).unref();
  if (children.size === 0) {
    process.exit(exitCode);
  }
}
