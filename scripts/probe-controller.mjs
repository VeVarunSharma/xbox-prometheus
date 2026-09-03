import { randomUUID } from "node:crypto";
import { spawn } from "node:child_process";
import path from "node:path";
import process from "node:process";
import readline from "node:readline";

import {
  PROTOCOL_VERSION,
  createDefaultConfig,
  decodeHelperMessage,
} from "../packages/protocol/dist/index.js";

const helper = spawn(
  path.resolve(
    `target/debug/controller-helper${process.platform === "win32" ? ".exe" : ""}`,
  ),
  ["--dry-run"],
  { stdio: ["pipe", "pipe", "inherit"] },
);
let sequence = 0;
let settled = false;

readline.createInterface({ input: helper.stdout }).on("line", (line) => {
  const message = decodeHelperMessage(line);
  if (message.type === "hello_ack") {
    send("apply_config", {
      revision: randomUUID(),
      config: createDefaultConfig(),
    });
  } else if (
    message.type === "device" &&
    message.payload.state === "connected"
  ) {
    settled = true;
    console.log(`Detected ${message.payload.name} (${message.payload.id})`);
    shutdown(0);
  }
});

send("hello", {
  appVersion: "controller-probe",
  supportedVersions: [PROTOCOL_VERSION],
});

const timeout = setTimeout(() => {
  if (!settled) {
    console.error("No supported controller was detected within five seconds.");
    shutdown(2);
  }
}, 5_000);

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

function shutdown(exitCode) {
  clearTimeout(timeout);
  send("shutdown", {});
  helper.once("exit", () => {
    process.exitCode = exitCode;
  });
}
