import { GlobalRegistrator } from "@happy-dom/global-registrator";
import { afterEach, beforeEach, expect, mock, test } from "bun:test";
import type { AppUiContext } from "@rentnerproxy/app-ui";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { hostPoolCopy } from "../features/HostPool/copy.ts";

if (!GlobalRegistrator.isRegistered) GlobalRegistrator.register();
Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
const sdk = await import("@rentnerproxy/app-ui/react");

const hostId = "550e8400-e29b-41d4-a716-446655440000";
let context: AppUiContext;
let answer: unknown;
let root: Root;
let container: HTMLDivElement;
const call = mock(async (_operation: string, _payload: unknown) => answer);
mock.module("@rentnerproxy/app-ui/react", () => ({
  ...sdk,
  useAppCall: () => call,
  useAppContext: () => context,
}));
const { default: HostPool } = await import("../features/HostPool/index.tsx");

beforeEach(() => {
  context = {
    theme: "light",
    locale: "en",
    route: "overview",
    ready: true,
    permissionKeys: ["pool-view"],
  };
  answer = {
    state: "pool",
    hostId,
    enabled: true,
    scheme: "https",
    policy: "first",
    members: [
      { host: "2001:db8::10", port: 443 },
      { host: "standby.test", port: 8443 },
    ],
    activeHealth: true,
    passiveHealth: false,
    retries: false,
  };
  call.mockClear();
  container = document.createElement("div");
  root = createRoot(container);
});

afterEach(async () => {
  await act(async () => root.unmount());
});

async function render() {
  await act(async () => root.render(<HostPool hostId={hostId} />));
  return container.innerHTML;
}

test("viewers see configured failover and ordered targets without requiring edit permission", async () => {
  context = { ...context, locale: "de" };
  const html = await render();
  expect(call.mock.calls).toEqual([["get-host-pool", { hostId }]]);
  expect(html).toContain(hostPoolCopy.de.strategies.first);
  expect(html).toContain(hostPoolCopy.de.noLiveHealth);
  expect(html.indexOf("[2001:db8::10]:443")).toBeLessThan(
    html.indexOf("standby.test:8443"),
  );
  expect(html).not.toContain(hostPoolCopy.de.editFallback);
  expect(html).not.toContain("ui-form");
});

test("distinguishes empty pool from an unsupported response", async () => {
  answer = { state: "no_pool", hostId };
  expect(await render()).toContain(hostPoolCopy.en.noPool);

  context = { ...context, ready: false };
  await render();
  context = { ...context, ready: true };
  answer = { state: "unsupported" };
  expect(await render()).toContain(hostPoolCopy.en.unsupported);
});

test("explains the user permission and the service read grant when access is denied", async () => {
  context = { ...context, permissionKeys: [] };
  const html = await render();
  expect(html).toContain("permission to view the proxy host");
  expect(html).toContain("service read grant for this host");
  expect(html).not.toContain("standby.test");
  expect(call.mock.calls).toEqual([]);
});

test("old Platform opens the edit route as read-only for a user with both app permissions", async () => {
  context = {
    ...context,
    route: "edit",
    permissionKeys: ["pool-view", "pool-edit"],
    locale: "de-DE",
  };
  const html = await render();
  expect(html).toContain(hostPoolCopy.de.editFallback);
  expect(html).toContain("standby.test");
  expect(html).not.toContain("ui-form");
  expect(call.mock.calls).toEqual([["get-host-pool", { hostId }]]);
});

test("a user with only view permission cannot load the edit fallback route", async () => {
  await render();
  context = { ...context, route: "edit" };
  const html = await render();
  expect(html).toContain(hostPoolCopy.en.editDenied);
  expect(html).not.toContain("standby.test");
  expect(html).not.toContain(hostPoolCopy.en.editFallback);
  expect(call.mock.calls).toEqual([["get-host-pool", { hostId }]]);
});

test("an edit grant alone does not disclose the pool on an old Platform", async () => {
  context = { ...context, route: "edit", permissionKeys: ["pool-edit"] };
  const html = await render();
  expect(html).toContain(hostPoolCopy.en.editFallback);
  expect(html).toContain(hostPoolCopy.en.denied);
  expect(html).not.toContain("standby.test");
  expect(call.mock.calls).toEqual([]);
});
