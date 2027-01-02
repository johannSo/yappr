import { getVersion } from "@tauri-apps/api/app";
import { useEffect, useState } from "react";
import { setup, useStatus, useSwitch } from "../android";
import { Dots } from "../Dots";
import { Languages, nameOf } from "../Languages";
import {
  Button,
  Dialog,
  Icon,
  Page,
  Round,
  Row,
  Section,
  Tag,
  Toggle,
} from "../parts";
import {
  changeSettings,
  transcriberOf,
  unpair,
  type Computer,
  type Snapshot,
} from "../phone";
import { Order, orderOf } from "./Order";

const LINKS = {
  connecting: ["ring", "connecting"],
  connected: ["live", "connected"],
  off: ["ring", "off"],
  "not-paired": ["danger", "pair it again"],
  "wrong-computer": ["danger", "pair it again"],
  "phone-too-old": ["danger", "update this phone"],
  "computer-too-old": ["danger", "needs an update"],
} as const;

export const Settings = ({
  now,
  chosen,
  onTyping,
  onKeyboard,
  onTile,
  onVoice,
  onAdd,
}: {
  now: Snapshot;
  chosen: Computer;
  onTyping: () => void;
  onKeyboard: () => void;
  onTile: () => void;
  onVoice: () => void;
  onAdd: () => void;
}) => {
  const status = useStatus();
  const bubble = useSwitch("bubble", status.bubbleEnabled, onTyping);
  const keyboard = useSwitch("keyboard", status.keyboardEnabled, onTyping);
  const [forgetting, setForgetting] = useState<Computer | null>(null);
  const [picking, setPicking] = useState(false);
  const [sorting, setSorting] = useState(false);
  const [spoken, setSpoken] = useState("");
  const [version, setVersion] = useState("");
  const { languages } = now.settings;
  useEffect(() => void nameOf(languages).then(setSpoken), [languages]);
  useEffect(() => void getVersion().then(setVersion), []);
  const far = transcriberOf(now) ?? chosen;

  if (sorting) {
    return <Order now={now} onBack={() => setSorting(false)} />;
  }
  if (picking) {
    return (
      <Page
        title="Languages"
        below="Everything you speak on this phone"
        onBack={() => setPicking(false)}
      >
        <Languages
          chosen={languages}
          onChange={(codes) =>
            void changeSettings(now.settings, { languages: codes })
          }
        />
      </Page>
    );
  }
  return (
    <Page title="Settings">
      <div className="field pair">
        <Person icon="phone" name={now.phone} below="You speak here" />
        <div className="between">
          <Dots height={78} scene="link" />
        </div>
        <Person
          icon={far.laptop ? "laptop" : "computer"}
          name={far.name}
          below={
            far.link === "connected" ? "Transcribes here" : LINKS[far.link][1]
          }
          far
        />
      </div>

      <Section>Your computers</Section>
      <div className="rows">
        {now.computers.map((c) => (
          <Row
            key={c.id}
            left={<Round name={c.laptop ? "laptop" : "computer"} />}
            title={
              <>
                {c.name} <Tag tone={LINKS[c.link][0]}>{LINKS[c.link][1]}</Tag>
              </>
            }
            below={c.version ? `Yappr ${c.version}` : "Turns speech into text"}
            right={
              <Button
                look="plain"
                size="small"
                onClick={() => setForgetting(c)}
              >
                Forget
              </Button>
            }
          />
        ))}
        {now.computers.length > 1 && (
          <Row
            title="Transcribe on"
            below={orderOf(now)
              .map((c) => c.name)
              .join(", then ")}
            right={<Icon name="forward" size={24} />}
            onClick={() => setSorting(true)}
          />
        )}
        <Row
          left={<Round name="scan" />}
          title="Add a computer"
          below="Then you choose where the text appears"
          right={<Icon name="forward" size={24} />}
          onClick={onAdd}
        />
        {status.localNetworkNeeded && !status.localNetwork && (
          <Row
            title="Allow nearby devices"
            below="Android doesn’t let Yappr reach your computers yet"
            right={
              <Button
                size="small"
                onClick={() => setup?.requestPermission("localNetwork")}
              >
                Allow
              </Button>
            }
          />
        )}
      </div>

      <Section>Speaking into other apps</Section>
      <div className="rows">
        <Row
          left={<Round name="bubble" />}
          title="Bubble"
          below={
            bubble.on
              ? "Shows up next to text fields"
              : "A microphone next to text fields"
          }
          toggle={
            <Toggle on={bubble.on} label="Bubble" onChange={bubble.change} />
          }
          onClick={onTyping}
        />
        <Row
          left={<Round name="keyboard" />}
          title="Keyboard"
          below={
            keyboard.on
              ? "Languages, corrections and learned words"
              : "Letters, with a microphone above them"
          }
          toggle={
            <Toggle
              on={keyboard.on}
              label="Keyboard"
              onChange={keyboard.change}
            />
          }
          onClick={keyboard.on ? onKeyboard : onTyping}
        />
        <Row
          left={<Round name="mic" />}
          title="Your own keyboard"
          below="Speak with the microphone button of SwiftKey and others"
          right={<Icon name="forward" size={24} />}
          onClick={onVoice}
        />
      </div>

      <Section>Notes</Section>
      <div className="rows">
        <Row
          left={<Round name="mic" />}
          title="A tile for notes"
          below="In Quick Settings. Speak one from any app"
          right={<Icon name="forward" size={24} />}
          onClick={onTile}
        />
      </div>

      <Section>Dictation</Section>
      <div className="rows">
        <Row
          title="Languages"
          below={spoken || "Any language"}
          right={<Icon name="forward" size={24} />}
          onClick={() => setPicking(true)}
        />
        <Row
          title="Keep a history"
          below="Only on this phone. Without it, only notes and recordings that failed are kept"
          right={
            <Toggle
              on={now.settings.keep_history}
              label="Keep a history"
              onChange={(on) =>
                void changeSettings(now.settings, { keep_history: on })
              }
            />
          }
        />
      </div>
      <p className="version">Yappr {version}</p>

      {forgetting && (
        <Dialog
          title={`Forget ${forgetting.name}?`}
          yes="Forget"
          onNo={() => setForgetting(null)}
          onYes={() => {
            setForgetting(null);
            void unpair(forgetting.id);
          }}
        >
          To use {forgetting.name} again, you need a new code from it. There, this phone
          stays in the list under Computers until you remove it.
        </Dialog>
      )}
    </Page>
  );
};

const Person = ({
  icon,
  name,
  below,
  far,
}: {
  icon: "phone" | "computer" | "laptop";
  name: string;
  below: string;
  far?: boolean;
}) => (
  <div className={far ? "person far" : "person"}>
    <span>
      <Icon name={icon} size={30} />
    </span>
    <b>{name}</b>
    <small>{below}</small>
  </div>
);
