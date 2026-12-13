import { describe, expect, test } from "bun:test";
import { validateAppUi } from "@rentnerproxy/app-contracts";
import app from "../../../app.config.json";
import api from "../../../api/openapi.json";
import { printEndpoint, readPoolView } from "../features/HostPool/response.ts";

const hostId = "550e8400-e29b-41d4-a716-446655440000";

describe("the host-scoped Load Balancer package", () => {
  test("declares independently authorized view and edit actions without an app write operation", () => {
    validateAppUi(
      {
        ...app,
        target: "linux-amd64",
        source: { repositoryId: "1", commit: "a".repeat(40) },
      },
      api,
    );
    expect(app.providers).toEqual([]);
    expect(app.capabilities).toEqual([
      { id: "proxy.hosts.read.v1", scope: "proxyHosts" },
    ]);
    expect(app).not.toHaveProperty("data");
    expect(Object.keys(api.paths)).toEqual(["/app/v1/api/get-host-pool"]);
    expect(
      api.paths["/app/v1/api/get-host-pool"].post["x-rentnerproxy-access"],
    ).toEqual({
      permissionKey: "pool-view",
      resource: { capability: app.capabilities[0], resourceIdField: "hostId" },
    });
    expect(app.version).toBe("0.2.0");
    expect(api.info.version).toBe(app.version);
    expect(app.permissions).toEqual(["pool-view", "pool-edit"]);
    expect(api["x-rentnerproxy-ui"].routes).toEqual(["overview", "edit"]);
    expect(
      api["x-rentnerproxy-extensions"].extensions.map(
        ({ target, id, permission, entry }) => ({
          target,
          id,
          permission,
          entry,
        }),
      ),
    ).toEqual([
      {
        target: "proxyHosts.table.rowAction",
        id: "view-upstream-pool",
        permission: "pool-view",
        entry: "overview",
      },
      {
        target: "proxyHosts.table.rowAction",
        id: "edit-upstream-pool",
        permission: "pool-edit",
        entry: "edit",
      },
    ]);
  });

  test("checks the response host before displaying members and keeps no pool separate", () => {
    const view = {
      state: "pool",
      hostId,
      enabled: true,
      scheme: "https",
      policy: "first",
      members: [
        { host: "2001:db8::1", port: 443 },
        { host: "fallback.test", port: 8443 },
      ],
      activeHealth: true,
      passiveHealth: false,
      retries: false,
    } satisfies NonNullable<ReturnType<typeof readPoolView>>;
    expect(readPoolView(view, hostId)).toEqual(view);
    expect(
      readPoolView(view, "550e8400-e29b-41d4-a716-446655440001"),
    ).toBeUndefined();
    expect(readPoolView({ ...view, liveHealth: true }, hostId)).toBeUndefined();
    expect(
      readPoolView(
        {
          ...view,
          members: [{ host: "http://example.test/secret", port: 443 }],
        },
        hostId,
      ),
    ).toBeUndefined();
    expect(readPoolView({ state: "no_pool", hostId }, hostId)?.state).toBe(
      "no_pool",
    );
    expect(readPoolView({ state: "unsupported" }, hostId)?.state).toBe(
      "unsupported",
    );
    expect(printEndpoint("2001:db8::1", 443)).toBe("[2001:db8::1]:443");
  });
});
