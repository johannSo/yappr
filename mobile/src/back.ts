// Android's back gesture closes what is open, and only then the app. It goes
// back in the page's own history, so whatever opens leaves a step there.

import { useEffect, useRef } from "react";

/** Steps of what just closed. */
let spare = 0;

export const useBack = (close: () => void, open = true) => {
  const latest = useRef(close);
  latest.current = close;
  useEffect(() => {
    if (!open) return;
    let gone = false;
    // One page may lead to another. Going back for the first would only arrive
    // when the second is open, and close that.
    if (spare > 0) spare -= 1;
    else history.pushState(null, "");
    const back = () => {
      gone = true;
      latest.current();
    };
    window.addEventListener("popstate", back, { once: true });
    return () => {
      window.removeEventListener("popstate", back);
      // Closed with a button: the step isn't needed any more.
      if (gone) return;
      spare += 1;
      queueMicrotask(() => {
        if (spare > 0) history.go(-spare);
        spare = 0;
      });
    };
  }, [open]);
};
