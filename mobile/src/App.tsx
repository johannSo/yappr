import { useEffect, useState } from "react";
import { setup, usePhase } from "./android";
import { Icon, Page, type IconName } from "./parts";
import { Dictation } from "./pages/Dictation";
import { History } from "./pages/History";
import { Keyboard } from "./pages/Keyboard";
import { Settings } from "./pages/Settings";
import { Shared } from "./pages/Shared";
import { Voice } from "./pages/Voice";
import {
  chosenOf,
  closeShown,
  useHistory,
  useShown,
  useSnapshot,
} from "./phone";
import { Setup } from "./setup/Setup";
import { Tile } from "./setup/Tile";
import { Typing } from "./setup/Typing";

type Tab = "dictation" | "history" | "settings";
const TABS: [Tab, string, IconName][] = [
  ["dictation", "Dictation", "mic"],
  ["history", "History", "history"],
  ["settings", "Settings", "settings"],
];

export const App = () => {
  const now = useSnapshot();
  const entries = useHistory();
  const shown = useShown();
  const phase = usePhase();
  const [tab, setTab] = useState<Tab>("dictation");
  const [open, setOpen] = useState<number | null>(null);
  const [typing, setTyping] = useState(false);
  const [keyboard, setKeyboard] = useState(false);
  const [tile, setTile] = useState(false);
  const [voice, setVoice] = useState(false);
  const [adding, setAdding] = useState(false);

  // The bubble, a keyboard or the tile is missing something and sent someone
  // here, or a note is done.
  useEffect(() => {
    const look = () => {
      if (document.visibilityState !== "visible") return;
      if (setup?.takeSetupRequest()) setTyping(true);
      if (setup?.takeKeyboardRequest()) {
        setTyping(false);
        setTile(false);
        setTab("settings");
        setKeyboard(true);
      }
      if (setup?.takeVoiceRequest()) {
        setTyping(false);
        setTile(false);
        setKeyboard(false);
        setTab("settings");
        setVoice(true);
      }
      if (setup?.takeTileRequest()) {
        setTyping(false);
        setTile(true);
      }
      const entry = setup?.takeHistoryRequest() ?? -1;
      if (entry >= 0) {
        setTyping(false);
        setTile(false);
        setKeyboard(false);
        setVoice(false);
        setOpen(entry || null);
        setTab("history");
      }
    };
    look();
    document.addEventListener("visibilitychange", look);
    window.addEventListener("asked", look);
    return () => {
      document.removeEventListener("visibilitychange", look);
      window.removeEventListener("asked", look);
    };
  }, []);

  if (!now || !entries) return null;
  const chosen = chosenOf(now);
  if (!chosen || !now.settings.setup_done || (adding && !shown)) {
    const another = chosen && now.settings.setup_done;
    return (
      <>
        <Setup
          key={another ? "another" : "first"}
          now={now}
          onDone={another ? () => setAdding(false) : undefined}
        />
        <Toast />
      </>
    );
  }
  return (
    <div className="app">
      {shown ? (
        <Shared
          key={shown.id}
          shown={shown}
          entry={entries.find((e) => e.id === shown.id)}
          onBack={() => void closeShown(shown.id)}
        />
      ) : typing ? (
        <Page title="Speak into other apps" onBack={() => setTyping(false)}>
          <Typing />
        </Page>
      ) : tile ? (
        <Tile chosen={chosen} onBack={() => setTile(false)} />
      ) : keyboard ? (
        <Keyboard now={now} onBack={() => setKeyboard(false)} />
      ) : voice ? (
        <Voice now={now} onBack={() => setVoice(false)} />
      ) : tab === "dictation" ? (
        <Dictation
          now={now}
          chosen={chosen}
          entries={entries}
          onOpen={(id) => {
            setOpen(id);
            setTab("history");
          }}
        />
      ) : tab === "history" ? (
        <History entries={entries} open={open} onOpen={setOpen} />
      ) : (
        <Settings
          now={now}
          chosen={chosen}
          onTyping={() => setTyping(true)}
          onKeyboard={() => setKeyboard(true)}
          onTile={() => setTile(true)}
          onVoice={() => setVoice(true)}
          onAdd={() => setAdding(true)}
        />
      )}
      <nav>
        {TABS.map(([id, label, icon]) => (
          <button
            key={id}
            type="button"
            aria-current={
              tab === id && !typing && !tile && !shown ? "page" : undefined
            }
            onClick={() => {
              if (shown) void closeShown(shown.id);
              setTyping(false);
              setKeyboard(false);
              setTile(false);
              setVoice(false);
              setOpen(null);
              setTab(id);
            }}
          >
            <Icon name={icon} size={24} />
            <span>{label}</span>
            {id === "dictation" && phase === "recording" && <i />}
          </button>
        ))}
      </nav>
      <Toast />
    </div>
  );
};

/** What became of a dictation, in the black of the desktop's pill. */
const Toast = () => {
  const [words, setWords] = useState<string | null>(null);
  useEffect(() => {
    let timer = 0;
    const say = (e: Event) => {
      setWords((e as CustomEvent<string>).detail);
      clearTimeout(timer);
      timer = window.setTimeout(() => setWords(null), 4000);
    };
    window.addEventListener("say", say);
    return () => {
      clearTimeout(timer);
      window.removeEventListener("say", say);
    };
  }, []);
  return (
    <div className="toast" role="status">
      {words && <span>{words}</span>}
    </div>
  );
};
