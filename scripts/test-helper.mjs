import { randomUUID } from "node:crypto";
import { spawn } from "node:child_process";
import path from "node:path";
import readline from "node:readline";
import process from "node:process";

import {
  PROTOCOL_VERSION,
  createDefaultConfig,
  decodeHelperMessage,
} from "../packages/protocol/dist/index.js";

const helperPath = path.resolve(
  `target/debug/controller-helper${process.platform === "win32" ? ".exe" : ""}`,
);
const helper = spawn(helperPath, ["--simulate", "--dry-run"], {
  stdio: ["pipe", "pipe", "pipe"],
});
const messages = [];
const waiters = [];
let sequence = 0;
let stderr = "";

helper.stderr.setEncoding("utf8");
helper.stderr.on("data", (chunk) => {
  stderr += chunk;
});
readline.createInterface({ input: helper.stdout }).on("line", (line) => {
  const message = decodeHelperMessage(line);
  messages.push(message);
  for (const waiter of waiters.splice(0)) {
    waiter();
  }
});

try {
  send("hello", {
    appVersion: "integration-test",
    supportedVersions: [PROTOCOL_VERSION],
  });
  await waitFor("hello_ack");

  const config = createDefaultConfig();
  config.activeProfileId = "copilot-cli";
  const revision = randomUUID();
  send("apply_config", { revision, config });
  await waitFor(
    "config_applied",
    (message) => message.payload.revision === revision,
  );

  send("simulate_input", {
    rightX: 0,
    rightY: 0,
    leftX: 0,
    leftY: 0,
    leftTrigger: 0,
    rightTrigger: 0,
    buttons: [],
  });
  await waitFor("device", (message) => message.payload.state === "connected");

  send("simulate_input", {
    rightX: 0,
    rightY: 0,
    leftX: 0,
    leftY: 0,
    leftTrigger: 0.8,
    rightTrigger: 0,
    buttons: [],
  });
  const opening = await waitFor(
    "wheel",
    (message) => message.payload.phase === "opening",
  );
  send("overlay_ack", { sessionId: opening.payload.sessionId });
  await waitFor(
    "wheel",
    (message) =>
      message.payload.phase === "active" &&
      message.payload.sessionId === opening.payload.sessionId,
  );

  send("simulate_input", {
    rightX: 0,
    rightY: -1,
    leftX: 0,
    leftY: 0,
    leftTrigger: 0.8,
    rightTrigger: 0,
    buttons: [],
  });
  await waitFor(
    "wheel",
    (message) =>
      message.payload.phase === "selection" &&
      message.payload.selectedIndex === 0,
  );

  send("simulate_input", {
    rightX: 0,
    rightY: -1,
    leftX: 0,
    leftY: 0,
    leftTrigger: 0,
    rightTrigger: 0,
    buttons: [],
  });
  await waitFor(
    "wheel",
    (message) =>
      message.payload.phase === "closed" &&
      message.payload.sessionId === opening.payload.sessionId,
  );

  const metrics = await waitFor("metrics");
  if (metrics.payload.inputLoopHz < 60) {
    throw new Error(
      `helper input loop ran at only ${metrics.payload.inputLoopHz.toFixed(1)} Hz`,
    );
  }
  if (metrics.payload.processingP95Ms > 16) {
    throw new Error(
      `helper processing p95 was ${metrics.payload.processingP95Ms.toFixed(2)} ms`,
    );
  }

  send("shutdown", {});
  const exitCode = await new Promise((resolve) => helper.once("exit", resolve));
  if (exitCode !== 0) {
    throw new Error(`helper exited with ${String(exitCode)}: ${stderr}`);
  }
  console.log("Helper protocol integration passed");
} catch (error) {
  helper.kill();
  console.error(error);
  if (stderr) {
    console.error(stderr);
  }
  process.exitCode = 1;
}

function send(type, payload) {
  helper.stdin.write(
    `${JSON.stringify({
      protocolVersion: PROTOCOL_VERSION,
      id: randomUUID(),
      seq: sequence++,
      timestampMs: Date.now(),
      type,
      payload,
    })}\n`,
  );
}

async function waitFor(type, predicate = () => true) {
  const deadline = Date.now() + 5_000;
  while (Date.now() < deadline) {
    const index = messages.findIndex(
      (message) => message.type === type && predicate(message),
    );
    if (index >= 0) {
      return messages.splice(index, 1)[0];
    }
    await new Promise((resolve) => {
      const timeout = setTimeout(resolve, 25);
      waiters.push(() => {
        clearTimeout(timeout);
        resolve();
      });
    });
  }
  throw new Error(`Timed out waiting for helper message ${type}`);
}
