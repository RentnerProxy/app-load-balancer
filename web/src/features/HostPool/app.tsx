import { mountAppUi } from "@rentnerproxy/app-ui/react";
import HostPool from "./index.tsx";
import { hostIdSchema } from "./response.ts";

const container = document.getElementById("root");
if (!container) throw new Error("Pool view mount is missing");
const fragment = new URLSearchParams(location.hash.slice(1));
const host = hostIdSchema.safeParse(fragment.get("hostId"));
const hostId =
  fragment.get("slot") === "proxyHostTab" && host.success
    ? host.data
    : undefined;
mountAppUi(<HostPool hostId={hostId} />, { container });
