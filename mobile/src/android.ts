// What only Android can do, from MainActivity.kt.

import { useEffect, useState } from "react";

export interface Status {
  microphone: boolean;
  localNetwork: boolean;
  /** Whether this Android asks about the local network at all. */
  localNetworkNeeded: boolean;
  keyboardEnabled: boolean;
  keyboardSelected: boolean;
  bubbleEnabled: boolean;
  /** Whether Android would show that a note is being recorded. */
  notifications: boolean;
  tileAdded: boolean;
  /** Whether this Android lets the app offer the tile. */
  tileOffered: boolean;
  voice: Voice;
}

/** How other keyboards get to Yappr, see voice.rs. */
export interface Voice {
  /** Yappr Voice is on in Android's list of keyboards. */
  method: boolean;
  /** Apps may ask Yappr for a text. */
  requests: boolean;
  /** The name of the keyboard in use, unless it's Yappr's own. */
  keyboard: string | null;
  reaches: "method" | "request" | "own" | "never" | "unknown";
  /** Another voice input that is on, which may be found first. */
  other: string | null;
}

/** What Yappr adds to other apps. */
export type Part = "bubble" | "keyboard" | "requests";

interface SetupBridge {
  bottom(): number;
  status(): string;
  takeSetupRequest(): boolean;
  takeKeyboardRequest(): boolean;
  takeTileRequest(): boolean;
  /** An entry's id, 0 for all of them, or -1 if nobody asked. */
  takeHistoryRequest(): number;
  takeVoiceRequest(): boolean;
  openInputMethods(): void;
  requestPermission(
    which: "microphone" | "localNetwork" | "notifications",
  ): void;
  addTile(): void;
  turn(which: Part, on: boolean): boolean;
  openKeyboardSettings(): void;
  openBubbleSettings(): void;
  openAppSettings(): void;
  showKeyboardPicker(): void;
}

interface DictationBridge {
  start(toComputer: boolean): void;
  stop(): void;
  cancel(): void;
  copy(text: string): void;
  feel(): void;
}

const bridges = window as unknown as {
  YapprSetup?: SetupBridge;
  YapprDictation?: DictationBridge;
};

export const setup = bridges.YapprSetup;
export const dictation = bridges.YapprDictation;

const makeRoom = (pixels: number) =>
  document.documentElement.style.setProperty("--bottom", `${pixels}px`);
makeRoom(setup?.bottom() ?? 0);
window.addEventListener("bottom", (e) =>
  makeRoom((e as CustomEvent<number>).detail),
);

const NOTHING: Status = {
  microphone: false,
  localNetwork: true,
  localNetworkNeeded: false,
  keyboardEnabled: false,
  keyboardSelected: false,
  bubbleEnabled: false,
  notifications: false,
  tileAdded: false,
  tileOffered: false,
  voice: {
    method: false,
    requests: false,
    keyboard: null,
    reaches: "unknown",
    other: null,
  },
};

const read = (): Status => {
  const json = setup?.status();
  return json ? (JSON.parse(json) as Status) : NOTHING;
};

/** Changes happen in Android's own settings, so it's read again and again. */
export const useStatus = (): Status => {
  const [status, setStatus] = useState(read);
  useEffect(() => {
    const look = () =>
      setStatus((old) => {
        const now = read();
        return JSON.stringify(now) === JSON.stringify(old) ? old : now;
      });
    const timer = setInterval(look, 700);
    document.addEventListener("visibilitychange", look);
    return () => {
      clearInterval(timer);
      document.removeEventListener("visibilitychange", look);
    };
  }, []);
  return status;
};

/**
 * The switch of the bubble or the keyboard. What only Android's settings can
 * turn on is explained by `ask`.
 */
export const useSwitch = (which: Part, on: boolean, ask: () => void) => {
  // Android takes a moment, the switch shouldn't.
  const [wanted, setWanted] = useState<boolean | null>(null);
  useEffect(() => {
    if (wanted === null) return;
    if (wanted === on) {
      setWanted(null);
      // It is back, but Android went over to another one meanwhile.
      if (on && which === "keyboard") setup?.showKeyboardPicker();
      return;
    }
    const timer = setTimeout(() => {
      setWanted(null);
      if (wanted) ask();
    }, 3000);
    return () => clearTimeout(timer);
  }, [wanted, on]);
  return {
    on: wanted ?? on,
    change: (yes: boolean) => {
      if (setup?.turn(which, yes)) setWanted(yes);
      else if (yes) ask();
    },
  };
};

export type Phase = "idle" | "recording" | "writing";

export const usePhase = (): Phase => {
  const [phase, setPhase] = useState<Phase>("idle");
  useEffect(() => {
    const change = (e: Event) => setPhase((e as CustomEvent<Phase>).detail);
    window.addEventListener("dictation", change);
    return () => window.removeEventListener("dictation", change);
  }, []);
  return phase;
};
