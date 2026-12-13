import { AppUiProblem } from "@rentnerproxy/app-ui";
import { useAppCall, useAppContext } from "@rentnerproxy/app-ui/react";
import { useEffect, useState } from "react";
import { hostPoolCopy } from "../copy.ts";
import { readPoolView } from "../response.ts";

type View = NonNullable<ReturnType<typeof readPoolView>>;
type Loaded = { hostId: string; view: View | "denied" | "unavailable" };

export function useHostPoolLogic(hostId: string | undefined) {
  const context = useAppContext();
  const call = useAppCall();
  const ready = context?.ready === true;
  const canRead = context?.permissionKeys?.includes("pool-view") === true;
  const labels =
    hostPoolCopy[/^de(?:-|$)/iu.test(context?.locale ?? "") ? "de" : "en"];
  const [loaded, setLoaded] = useState<Loaded>();
  useEffect(() => {
    setLoaded(undefined);
    if (!ready || !canRead || hostId === undefined) return;
    let live = true;
    void call("get-host-pool", { hostId }).then(
      (data) => {
        if (live)
          setLoaded({
            hostId,
            view: readPoolView(data, hostId) ?? "unavailable",
          });
      },
      (error: unknown) => {
        if (live)
          setLoaded({
            hostId,
            view:
              error instanceof AppUiProblem && error.status === 403
                ? "denied"
                : "unavailable",
          });
      },
    );
    return () => {
      live = false;
    };
  }, [call, canRead, hostId, ready]);

  const view =
    ready && canRead && loaded?.hostId === hostId ? loaded?.view : undefined;
  return { state: { labels, denied: ready && !canRead, view } };
}
