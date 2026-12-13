import { z } from "zod";

export const hostIdSchema = z
  .string()
  .regex(/^[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}$/u);

const replySchema = z.discriminatedUnion("state", [
  z.strictObject({ state: z.literal("unsupported") }),
  z.strictObject({ state: z.literal("no_pool"), hostId: hostIdSchema }),
  z.strictObject({
    state: z.literal("pool"),
    hostId: hostIdSchema,
    enabled: z.boolean(),
    scheme: z.enum(["http", "https"]),
    policy: z.enum(["first", "round_robin"]),
    members: z
      .array(
        z.strictObject({
          host: z.union([z.ipv6(), z.string().regex(/^[a-z0-9.-]{1,253}$/u)]),
          port: z.number().int().min(1).max(65535),
        }),
      )
      .min(1)
      .max(16),
    activeHealth: z.boolean(),
    passiveHealth: z.boolean(),
    retries: z.boolean(),
  }),
]);

export function readPoolView(data: unknown, hostId: string) {
  const reply = replySchema.safeParse(data);
  if (
    !reply.success ||
    ("hostId" in reply.data && reply.data.hostId !== hostId)
  )
    return;
  return reply.data;
}

export function printEndpoint(host: string, port: number): string {
  return host.includes(":") ? "[" + host + "]:" + port : host + ":" + port;
}
