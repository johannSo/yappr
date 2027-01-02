// How to talk, the dots, and what was said today.

import { useRef } from "react";
import { dictation, usePhase, useStatus } from "../android";
import { Dots } from "../Dots";
import { Button, Card, Icon, Page, Section } from "../parts";
import {
  changeSettings,
  choose,
  reconnect,
  transcriberOf,
  type Computer,
  type Entry,
  type Snapshot,
} from "../phone";
import { dayOf, EntryRow } from "./History";
import { orderOf } from "./Order";

/** Shorter than this is a tap. */
const TAP = 350;

/** Only an old Yappr can't. Whether it's allowed is another question. */
const canType = (c: Computer) =>
  c.link !== "connected" || c.typing !== "impossible";

export const Dictation = ({
  now,
  chosen,
  entries,
  onOpen,
}: {
  now: Snapshot;
  chosen: Computer;
  entries: Entry[];
  onOpen: (id: number) => void;
}) => {
  const phase = usePhase();
  const status = useStatus();
  const { name, link } = chosen;
  const there = now.settings.to_computer && canType(chosen);
  // Another computer transcribes while the first choice can't.
  const first = orderOf(now)[0] ?? chosen;
  const transcriber = transcriberOf(now);
  const helper = transcriber?.id === first.id ? undefined : transcriber?.name;
  const stepped_in =
    now.computers.find((c) => c.id === now.stepped_in)?.name ?? helper;
  // What it means that someone is off: one for its model, one for its cursor.
  const off: [Computer, string][] = [];
  if (first.link === "off") {
    const copied =
      there && first === chosen ? ", and the text is copied on this phone" : "";
    off.push([
      first,
      helper
        ? `Until it’s back, ${helper} turns speech into text${copied}.`
        : "Turn it on, or check the network. Until then your recordings wait here.",
    ]);
  }
  if (there && link === "off" && first !== chosen)
    off.push([chosen, "Until it’s back, the text is copied on this phone."]);
  const today = entries
    // What is being said right now is in the title already.
    .filter((e) => dayOf(e.id) === "Today" && !(e.busy && phase !== "idle"))
    .slice(0, 20);

  // Held, it records until it's let go. Tapped, until the next tap.
  const pressed = useRef({ at: 0, began: false });
  const down = (e: React.PointerEvent<HTMLButtonElement>) => {
    e.currentTarget.setPointerCapture(e.pointerId);
    dictation?.feel();
    pressed.current = { at: Date.now(), began: phase === "idle" };
    if (phase === "idle") dictation?.start(there);
  };
  const up = () => {
    const { at, began } = pressed.current;
    if (at === 0) return;
    pressed.current.at = 0;
    if (phase === "writing" && !began) return;
    if (!began || Date.now() - at > TAP) dictation?.stop();
  };

  const [title, below] = {
    idle: [
      "Hold and speak",
      there
        ? `The text appears on ${name}`
        : "The text is copied on this phone",
    ],
    recording: ["Listening", "Let go when you’re done"],
    writing: [
      "Writing",
      stepped_in ? `Using ${stepped_in}` : "Your text is on its way",
    ],
  }[phase];

  return (
    <Page title={title} below={below}>
      <div className="where" role="radiogroup" aria-label="Where the text goes">
        {/* What is being said goes where it was meant to go at the start. */}
        {now.computers.map((c) => (
          <button
            key={c.id}
            type="button"
            role="radio"
            aria-checked={there && c.id === chosen.id}
            disabled={phase !== "idle" || !canType(c)}
            onClick={() => void choose(c.id)}
          >
            <Icon name={c.laptop ? "laptop" : "computer"} size={18} />
            <span>{c.name}</span>
            {c.link === "off" && <small>off</small>}
          </button>
        ))}
        <button
          type="button"
          role="radio"
          aria-checked={!there}
          disabled={phase !== "idle"}
          onClick={() =>
            void changeSettings(now.settings, { to_computer: false })
          }
        >
          <Icon name="phone" size={18} />
          <span>This phone</span>
        </button>
      </div>
      <div className="field">
        <Dots
          height={150}
          scene={
            phase === "recording"
              ? "voice"
              : phase === "writing"
                ? "writing"
                : "idle"
          }
        />
        {/* Not next to the button: it would appear under the finger that
            began, and take the tap that was meant to stop. */}
        {phase !== "idle" && (
          <button
            type="button"
            className="throw"
            aria-label="Throw away"
            onClick={() => dictation?.cancel()}
          >
            <Icon name="close" size={24} />
          </button>
        )}
      </div>
      <div className="talk">
        <button
          type="button"
          className={phase}
          onPointerDown={down}
          onPointerUp={up}
          onPointerCancel={up}
          onContextMenu={(e) => e.preventDefault()}
          disabled={phase === "writing"}
        >
          <Icon name="mic" size={26} />
          <span>
            {phase === "recording"
              ? "Listening"
              : phase === "writing"
                ? "Writing"
                : "Hold and speak"}
          </span>
        </button>
      </div>

      {off.map(([c, words]) => (
        <Card
          key={c.id}
          title={`${c.name} is off`}
          action={
            <Button size="small" onClick={() => void reconnect()}>
              Try again
            </Button>
          }
        >
          {!status.localNetwork
            ? "This phone may not look for it. Allow nearby devices in Settings."
            : words}
        </Card>
      ))}
      {(link === "not-paired" || link === "wrong-computer") && (
        <Card title={`${name} doesn’t know this phone any more`}>
          Forget it in Settings, then pair it with a new code.
        </Card>
      )}
      {link === "phone-too-old" && (
        <Card title="This phone needs a newer Yappr">
          Get it from the same place as this one.
        </Card>
      )}
      {link === "computer-too-old" && (
        <Card title={`${name} needs a newer Yappr`}>Update it there.</Card>
      )}
      {first.link === "connected" && first.no_model && !helper && (
        <Card title={`${first.name} has no model yet`}>
          Open Yappr there and download one.
        </Card>
      )}
      {link === "connected" &&
        now.settings.to_computer &&
        chosen.typing === "not-allowed" && (
          <Card title={`${name} doesn’t let this phone type yet`}>
            Open Yappr there, go to Computers, and turn on “Let {now.phone} type
            here”. Until then the text is copied on this phone.
          </Card>
        )}
      {link === "connected" && chosen.typing === "impossible" && (
        <Card title={`${name} can’t type for you yet`}>
          It needs a newer Yappr for that. Until then the text is copied on this
          phone.
        </Card>
      )}

      {today.length > 0 && (
        <>
          <Section>Today</Section>
          <div className="rows">
            {today.map((e) => (
              <EntryRow key={e.id} entry={e} onClick={() => onOpen(e.id)} />
            ))}
          </div>
        </>
      )}
      {entries.length === 0 && phase === "idle" && (
        <div className="nothing">
          <h2>Say something</h2>
          <p>What you say shows up here too.</p>
        </div>
      )}
    </Page>
  );
};
