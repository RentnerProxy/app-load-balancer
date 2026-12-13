import { AppUiProblem } from "@rentnerproxy/app-ui";
import { useAppCall, useAppContext } from "@rentnerproxy/app-ui/react";
import { useEffect, useState } from "react";
import { hostPoolCopy } from "../copy.ts";
import { readPoolView } from "../response.ts";

type View = NonNullable<ReturnType<typeof readPoolView>>;
type Loaded = {
  hostId: string;
  route: string;
  view: View | "denied" | "unavailable";
};

export function useHostPoolLogic(hostId: string | undefined) {
  const context = useAppContext();
  const call = useAppCall();
  const ready = context?.ready === true;
  const route = context?.route ?? "overview";
  const isEdit = route === "edit";
  const canEdit = context?.permissionKeys?.includes("pool-edit") === true;
  const canRead =
    context?.permissionKeys?.includes("pool-view") === true &&
    (route === "overview" || (isEdit && canEdit));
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
            route,
            view: readPoolView(data, hostId) ?? "unavailable",
          });
      },
      (error: unknown) => {
        if (live)
          setLoaded({
            hostId,
            route,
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
  }, [call, canRead, hostId, ready, route]);

  const view =
    ready && canRead && loaded?.hostId === hostId && loaded?.route === route
      ? loaded?.view
      : undefined;
  return {
    state: {
      labels,
      editFallback: ready && isEdit && canEdit && hostId !== undefined,
      editDenied: ready && isEdit && !canEdit,
      denied: ready && !canRead,
      view,
    },
  };
}
