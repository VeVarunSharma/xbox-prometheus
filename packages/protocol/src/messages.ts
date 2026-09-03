import { z } from "zod";

import { appConfigSchema, controllerButtonSchema } from "./config.js";

export const PROTOCOL_VERSION = 1;

const baseEnvelopeShape = {
  protocolVersion: z.literal(PROTOCOL_VERSION),
  id: z.string().uuid(),
  seq: z.number().int().nonnegative(),
  timestampMs: z.number().nonnegative(),
};

const envelope = <T extends string, S extends z.ZodType>(type: T, payload: S) =>
  z
    .object({
      ...baseEnvelopeShape,
      type: z.literal(type),
      payload,
    })
    .strict();

export const clientMessageSchema = z.discriminatedUnion("type", [
  envelope(
    "hello",
    z
      .object({
        appVersion: z.string(),
        supportedVersions: z.array(z.number().int()),
      })
      .strict(),
  ),
  envelope(
    "apply_config",
    z.object({ revision: z.string().uuid(), config: appConfigSchema }).strict(),
  ),
  envelope(
    "set_suspended",
    z.object({ suspended: z.boolean(), reason: z.string().max(128) }).strict(),
  ),
  envelope("overlay_ack", z.object({ sessionId: z.string().uuid() }).strict()),
  envelope("heartbeat", z.object({}).strict()),
  envelope("shutdown", z.object({}).strict()),
  envelope(
    "simulate_input",
    z
      .object({
        rightX: z.number().min(-1).max(1),
        rightY: z.number().min(-1).max(1),
        leftX: z.number().min(-1).max(1),
        leftY: z.number().min(-1).max(1),
        leftTrigger: z.number().min(0).max(1),
        rightTrigger: z.number().min(0).max(1),
        buttons: z.array(controllerButtonSchema),
      })
      .strict(),
  ),
]);

export const helperMessageSchema = z.discriminatedUnion("type", [
  envelope(
    "hello_ack",
    z
      .object({
        helperVersion: z.string(),
        selectedVersion: z.number().int(),
        capabilities: z.array(z.string()),
      })
      .strict(),
  ),
  envelope(
    "config_applied",
    z.object({ revision: z.string().uuid() }).strict(),
  ),
  envelope(
    "config_rejected",
    z.object({ revision: z.string().uuid(), message: z.string() }).strict(),
  ),
  envelope(
    "device",
    z
      .object({
        state: z.enum(["connected", "disconnected"]),
        id: z.string(),
        name: z.string(),
      })
      .strict(),
  ),
  envelope(
    "runtime",
    z
      .object({
        state: z.enum(["starting", "ready", "suspended", "degraded"]),
        reason: z.string().nullable(),
      })
      .strict(),
  ),
  envelope(
    "permission",
    z
      .object({
        accessibility: z.enum(["granted", "denied", "not_required", "unknown"]),
      })
      .strict(),
  ),
  envelope(
    "wheel",
    z
      .object({
        phase: z.enum(["opening", "active", "selection", "closed"]),
        sessionId: z.string().uuid(),
        selectedIndex: z.number().int().min(0).max(7).nullable(),
        reason: z.string().nullable(),
      })
      .strict(),
  ),
  envelope(
    "fault",
    z
      .object({
        code: z.string(),
        message: z.string(),
        recoverable: z.boolean(),
      })
      .strict(),
  ),
  envelope(
    "metrics",
    z
      .object({
        sampleWindow: z.number().int().positive(),
        inputLoopHz: z.number().nonnegative(),
        processingP95Ms: z.number().nonnegative(),
      })
      .strict(),
  ),
  envelope("pong", z.object({}).strict()),
]);

export type ClientMessage = z.infer<typeof clientMessageSchema>;
export type HelperMessage = z.infer<typeof helperMessageSchema>;

export function decodeHelperMessage(line: string): HelperMessage {
  if (line.length > 1_048_576) {
    throw new Error("Helper protocol line exceeds 1 MiB");
  }

  return helperMessageSchema.parse(JSON.parse(line));
}
