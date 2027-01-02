// The tile that records notes: what it needs, and how to get it into Quick
// Settings.

import { setup, useStatus } from "../android";
import { Button, Page, Round, Row, Tag } from "../parts";
import type { Computer } from "../phone";

export const Tile = ({
  chosen,
  onBack,
}: {
  chosen: Computer;
  onBack: () => void;
}) => {
  const status = useStatus();
  const forgotten =
    chosen.link === "not-paired" || chosen.link === "wrong-computer";
  const ready = status.microphone && status.notifications && !forgotten;
  return (
    <Page
      title="Notes from any app"
      below={
        ready
          ? "Tap the tile, speak, and tap it again"
          : "Something is still missing for that"
      }
      onBack={onBack}
    >
      <div className="rows">
        {forgotten && (
          <Row
            title={`${chosen.name} doesn’t know this phone any more`}
            below="Forget it in Settings, then pair it with a new code"
          />
        )}
        <Row
          left={<Round name="mic" />}
          title="Microphone"
          below="Choose “While using the app”"
          right={
            status.microphone ? (
              <Tag tone="live">allowed</Tag>
            ) : (
              <Button
                size="small"
                onClick={() => setup?.requestPermission("microphone")}
              >
                Allow
              </Button>
            )
          }
        />
        <Row
          left={<Round name="bubble" />}
          title="Notifications"
          below="One shows that Yappr listens, and can throw the note away"
          right={
            status.notifications ? (
              <Tag tone="live">allowed</Tag>
            ) : (
              <Button
                size="small"
                onClick={() => setup?.requestPermission("notifications")}
              >
                Allow
              </Button>
            )
          }
        />
        <Row
          left={<Round name="phone" />}
          title="The tile"
          below={
            status.tileAdded || status.tileOffered
              ? "Swipe down from the top to find it"
              : "Swipe down twice from the top, tap the pencil, and drag “Yappr note” to the others"
          }
          right={
            status.tileAdded ? (
              <Tag tone="live">added</Tag>
            ) : (
              status.tileOffered && (
                <Button size="small" onClick={() => setup?.addTile()}>
                  Add
                </Button>
              )
            )
          }
        />
      </div>
      <p className="soft">
        Your note goes into the History, and is never typed anywhere. If no
        computer can be reached, the recording waits there. Hold the tile to see
        your notes. While the phone is locked, it asks you to unlock it first.
      </p>
    </Page>
  );
};
