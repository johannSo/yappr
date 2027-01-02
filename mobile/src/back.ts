// Android's back gesture closes what is open, and only then the app. It goes
// back in the page's own history, so whatever opens leaves a step there.

import { useEffect, useRef } from "react";

/** What is open, the last one on top. The gesture only closes that one. */
const open: (() => void)[] = [];
/** On the way back because something was closed with a button. */
let going = false;

/** How many steps there are. Each one has its number. */
const steps = () => (history.state as number | null) ?? 0;

/**
 * As many steps as there are open things. Not at once for each: one may take
 * the place of another, such as what another app shared.
 */
const even = () => {
  if (going) return;
  const extra = steps() - open.length;
  if (extra > 0) {
    going = true;
    history.go(-extra);
  }
  for (let n = extra; n < 0; n += 1) history.pushState(steps() + 1, "");
};

window.addEventListener("popstate", () => {
  if (going) {
    going = false;
    // Something else may have opened meanwhile.
    even();
  } else {
    while (open.length > steps()) open.pop()?.();
  }
});

export const useBack = (close: () => void, isOpen = true) => {
  const latest = useRef(close);
  latest.current = close;
  useEffect(() => {
    if (!isOpen) return;
    const back = () => latest.current();
    open.push(back);
    queueMicrotask(even);
    return () => {
      const at = open.indexOf(back);
      if (at >= 0) open.splice(at, 1);
      queueMicrotask(even);
    };
  }, [isOpen]);
};
