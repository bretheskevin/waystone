import { useQueryClient } from "@tanstack/react-query";
import { useEffect } from "react";
import { logUi } from "@/lib/api";
import { refreshStaleLibrary } from "@/lib/queries";

// A desktop window stays visible behind other apps, so coming back to it is a focus, not a
// visibility change: rescan then, to show what an emulator wrote meanwhile. Renders nothing.
export function WindowFocusRefresh(): null {
  const qc = useQueryClient();

  useEffect(() => {
    const onFocus = () => {
      logUi("info", "window focused, rescanning the library if stale");
      refreshStaleLibrary(qc);
    };
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, [qc]);

  return null;
}
