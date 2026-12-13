import { GlobalRegistrator } from "@happy-dom/global-registrator";
import { expect, mock, test } from "bun:test";
import { renderToStaticMarkup } from "react-dom/server";
import { hostPoolCopy } from "../features/HostPool/copy.ts";
import type { useHostPoolLogic } from "../features/HostPool/Hooks/useHostPoolLogic.ts";

const hostId = "550e8400-e29b-41d4-a716-446655440000";
type State = ReturnType<typeof useHostPoolLogic>["state"];
let state: State;
mock.module("../features/HostPool/Hooks/useHostPoolLogic.ts", () => ({
  useHostPoolLogic: () => ({ state }),
}));
if (!GlobalRegistrator.isRegistered) GlobalRegistrator.register();
const { default: HostPool } = await import("../features/HostPool/index.tsx");

test("renders configured failover and ordered targets without a live-health claim", () => {
  state = {
    labels: hostPoolCopy.de,
    denied: false,
    view: {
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
    },
  };
  const html = renderToStaticMarkup(<HostPool hostId={hostId} />);
  expect(html).toContain(hostPoolCopy.de.strategies.first);
  expect(html).toContain(hostPoolCopy.de.noLiveHealth);
  expect(html.indexOf("[2001:db8::10]:443")).toBeLessThan(
    html.indexOf("standby.test:8443"),
  );
  expect(html).not.toContain("ui-form");
});

test("distinguishes empty pool and unsupported response", () => {
  for (const [view, message] of [
    [{ state: "no_pool", hostId }, hostPoolCopy.en.noPool],
    [{ state: "unsupported" }, hostPoolCopy.en.unsupported],
  ] as const) {
    state = { labels: hostPoolCopy.en, denied: false, view };
    expect(renderToStaticMarkup(<HostPool hostId={hostId} />)).toContain(
      message,
    );
  }
});

test("explains the user permission and the service read grant when access is denied", () => {
  state = { labels: hostPoolCopy.en, denied: false, view: "denied" };
  const html = renderToStaticMarkup(<HostPool hostId={hostId} />);
  expect(html).toContain("permission to view the proxy host");
  expect(html).toContain("service read grant for this host");
  expect(html).not.toContain("standby.test");
  state = { labels: hostPoolCopy.de, denied: true, view: undefined };
  const german = renderToStaticMarkup(<HostPool hostId={hostId} />);
  expect(german).toContain("Leserechte für den Proxy-Host");
  expect(german).toContain("Dienst diesen Host lesen dürfen");
});
