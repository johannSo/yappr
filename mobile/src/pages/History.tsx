// Everything that was said on this phone.

import { useState } from "react";
import { dictation } from "../android";
import { Button, Dialog, Page, Section } from "../parts";
import { again, clearHistory, remove, type Entry } from "../phone";

/** "Today", "Yesterday", "Monday", then "12 March". */
export const dayOf = (at: number, now = Date.now()): string => {
  const noon = (t: number) => new Date(t).setHours(12, 0, 0, 0);
  const ago = Math.round((noon(now) - noon(at)) / 86_400_000);
  const date = new Date(at);
  if (ago <= 0) return "Today";
  if (ago === 1) return "Yesterday";
  if (ago < 7) return date.toLocaleDateString("en-GB", { weekday: "long" });
  const other = date.getFullYear() !== new Date(now).getFullYear();
  return date.toLocaleDateString("en-GB", {
    day: "numeric",
    month: "long",
    year: other ? "numeric" : undefined,
  });
};

const timeOf = (at: number) =>
  new Date(at).toLocaleTimeString("en-GB", {
    hour: "2-digit",
    minute: "2-digit",
  });

export const EntryRow = ({
  entry,
  onClick,
}: {
  entry: Entry;
  onClick: () => void;
}) => (
  <button type="button" className="entry" onClick={onClick}>
    <time>{timeOf(entry.id)}</time>
    {entry.text ? (
      <span className="words">{entry.text}</span>
    ) : entry.busy ? (
      <span className="words soft">Writing</span>
    ) : (
      <span className="words failed">Not transcribed, {lower(entry)}</span>
    )}
  </button>
);

/** Names of computers keep their spelling. */
const lower = (entry: Entry) =>
  (entry.problem ?? "something went wrong").replace(/^Yappr was/, "Yappr was");

export const History = ({
  entries,
  open,
  onOpen,
}: {
  entries: Entry[];
  open: number | null;
  onOpen: (id: number | null) => void;
}) => {
  const [search, setSearch] = useState("");
  const [clearing, setClearing] = useState(false);
  const chosen = entries.find((e) => e.id === open);
  if (chosen) return <Detail entry={chosen} onBack={() => onOpen(null)} />;

  const wanted = search.trim().toLowerCase();
  const found = entries.filter(
    (e) => wanted === "" || e.text?.toLowerCase().includes(wanted),
  );
  const days = [...new Set(found.map((e) => dayOf(e.id)))];
  return (
    <Page
      title="History"
      aside={
        entries.length > 0 && (
          <Button look="plain" size="small" onClick={() => setClearing(true)}>
            Clear all
          </Button>
        )
      }
    >
      {entries.length === 0 ? (
        <div className="nothing">
          <h2>Nothing yet</h2>
          <p>What you say on this phone shows up here.</p>
        </div>
      ) : (
        <input
          className="input"
          type="search"
          placeholder="Find something you said"
          value={search}
          onChange={(e) => setSearch(e.target.value)}
        />
      )}
      {entries.length > 0 && found.length === 0 && (
        <div className="nothing">
          <h2>Nothing found</h2>
          <p>Try fewer letters.</p>
        </div>
      )}
      {days.map((day) => (
        <section key={day}>
          <Section>{day}</Section>
          <div className="rows">
            {found
              .filter((e) => dayOf(e.id) === day)
              .map((e) => (
                <EntryRow key={e.id} entry={e} onClick={() => onOpen(e.id)} />
              ))}
          </div>
        </section>
      ))}
      {clearing && (
        <Dialog
          title="Clear the history?"
          yes="Clear all"
          onNo={() => setClearing(false)}
          onYes={() => {
            setClearing(false);
            void clearHistory();
          }}
        >
          All texts and recordings on this phone are deleted. That can’t be
          undone.
        </Dialog>
      )}
    </Page>
  );
};

export const Detail = ({
  entry,
  onBack,
}: {
  entry: Entry;
  onBack: () => void;
}) => {
  const [copied, setCopied] = useState(false);
  return (
    <Page
      title={`${dayOf(entry.id)}, ${timeOf(entry.id)}`}
      below={
        entry.typed_on
          ? `Typed on ${entry.typed_on}`
          : entry.shared && "Shared from another app"
      }
      onBack={onBack}
    >
      <div className="detail">
        {entry.text ? (
          <p className="said">{entry.text}</p>
        ) : entry.busy ? (
          <p className="said soft">Writing</p>
        ) : (
          <>
            <p className="said failed">Not transcribed, {lower(entry)}</p>
            <p className="soft">The recording is safe.</p>
          </>
        )}
        <div className="choices">
          {entry.text && (
            <Button
              look="main"
              icon={copied ? "check" : "copy"}
              onClick={() => {
                dictation?.copy(entry.text ?? "");
                setCopied(true);
                setTimeout(() => setCopied(false), 1500);
              }}
            >
              {copied ? "Copied" : "Copy"}
            </Button>
          )}
          {!entry.text && !entry.busy && (
            <Button
              look="main"
              icon="retry"
              onClick={() => void again(entry.id)}
            >
              Try again
            </Button>
          )}
          {!entry.busy && (
            <Button
              look="danger"
              onClick={() => {
                onBack();
                void remove(entry.id);
              }}
            >
              Delete
            </Button>
          )}
        </div>
      </div>
    </Page>
  );
};
