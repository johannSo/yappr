// What became of a recording that another app shared.

import { Card, Page } from "../parts";
import type { Entry, Shown } from "../phone";
import { Detail } from "./History";

const REFUSED: Record<NonNullable<Shown["refused"]>, [string, string]> = {
  "too-long": [
    "That one is too long",
    "Yappr can listen to 30 minutes at a time. Share a shorter one.",
  ],
  unreadable: [
    "Yappr can’t play this file",
    "It may be broken, or it isn’t a recording.",
  ],
  silent: ["Nobody spoke", "There were no words in this recording."],
  storage: [
    "This phone is full",
    "There’s no space left for the recording. Make some, then share it again.",
  ],
};

export const Shared = ({
  shown,
  entry,
  onBack,
}: {
  shown: Shown;
  entry?: Entry;
  onBack: () => void;
}) => {
  if (!shown.refused && entry) return <Detail entry={entry} onBack={onBack} />;
  const [title, words] = shown.refused ? REFUSED[shown.refused] : [];
  return (
    <Page title="Shared with Yappr" onBack={onBack}>
      {title && <Card title={title}>{words}</Card>}
    </Page>
  );
};
