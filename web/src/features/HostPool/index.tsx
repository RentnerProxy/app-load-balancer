import {
  Alert,
  Badge,
  DescriptionItem,
  DescriptionList,
  Dialog,
  Stack,
  State,
  Text,
} from "@rentnerproxy/app-ui/react";
import { useHostPoolLogic } from "./Hooks/useHostPoolLogic.ts";
import { printEndpoint } from "./response.ts";

export default function HostPool({
  hostId,
}: {
  readonly hostId: string | undefined;
}) {
  const {
    state: { labels, denied, editFallback, editDenied, view },
  } = useHostPoolLogic(hostId);
  return (
    <Dialog heading={labels.title} size="md" onClose={() => {}}>
      <Stack gap="sm">
        {editFallback ? <Alert tone="info">{labels.editFallback}</Alert> : null}
        {hostId === undefined ? (
          <Alert tone="negative">{labels.noHost}</Alert>
        ) : editDenied ? (
          <Alert tone="info">{labels.editDenied}</Alert>
        ) : denied || view === "denied" ? (
          <Alert tone="info">{labels.denied}</Alert>
        ) : view === "unavailable" ? (
          <Alert tone="negative">{labels.unavailable}</Alert>
        ) : view === undefined ? (
          <State kind="loading" heading={labels.loading} />
        ) : view.state === "unsupported" ? (
          <Alert tone="warning">{labels.unsupported}</Alert>
        ) : view.state === "no_pool" ? (
          <State kind="empty" heading={labels.noPool} />
        ) : (
          <Stack gap="md">
            <Badge
              label={view.enabled ? labels.enabled : labels.disabled}
              tone={view.enabled ? "info" : "paused"}
            />
            <Text>{labels.configured}</Text>
            <DescriptionList>
              <DescriptionItem label={labels.strategy}>
                {labels.strategies[view.policy]}
              </DescriptionItem>
              <DescriptionItem label={labels.protocol}>
                {view.scheme.toUpperCase()}
              </DescriptionItem>
              <DescriptionItem label={labels.active}>
                {view.activeHealth ? labels.on : labels.off}
              </DescriptionItem>
              <DescriptionItem label={labels.passive}>
                {view.passiveHealth ? labels.on : labels.off}
              </DescriptionItem>
              <DescriptionItem label={labels.retries}>
                {view.retries ? labels.on : labels.off}
              </DescriptionItem>
            </DescriptionList>
            <Text>{labels.members}</Text>
            <DescriptionList>
              {view.members.map(({ host, port }, index) => (
                <DescriptionItem
                  key={host + ":" + port}
                  label={String(index + 1)}
                  mono
                >
                  {printEndpoint(host, port)}
                </DescriptionItem>
              ))}
            </DescriptionList>
            <Text tone="muted" size="sm">
              {labels.noLiveHealth}
            </Text>
          </Stack>
        )}
      </Stack>
    </Dialog>
  );
}
