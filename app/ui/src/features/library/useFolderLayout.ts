import { keepPreviousData, useQuery, useQueryClient } from "@tanstack/react-query";
import { useCallback, useState } from "react";
import { api, logUi } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { keys } from "@/lib/queries";
import type { DetectedLayout, FolderLayout, FolderRefusal } from "@/lib/types";
import { useDebounced } from "@/lib/useDebounced";
import type { FolderChange } from "./FolderField";

// A typed folder is read once typing stops; a browsed one at once.
const TYPING_PAUSE_MS = 300;

// Where reading the source folder stands. "seed": the user has not changed the folder, the
// stored or proposed layout holds. "refused": the folder is empty, missing or unreadable.
type FolderCheck =
  | { state: "seed" }
  | { state: "blank" }
  | { state: "reading" }
  | { state: "failed"; error: unknown }
  | { state: "refused"; layout: FolderRefusal }
  | { state: "detected"; layout: DetectedLayout };

async function detectFolderLayout(path: string): Promise<FolderLayout> {
  try {
    const layout = await api.detectFolderLayout(path);
    if (layout.kind === "detected") {
      logUi("info", `folder layout: detected ${layout.adapter} systems=${layout.systems.join(",")}`);
    } else {
      logUi("info", `folder layout: ${layout.kind}`);
    }
    return layout;
  } catch (err) {
    logUi("warn", `folder layout: check failed: ${errorMessage(err)}`);
    throw err;
  }
}

// What the source folder `path` holds, read once the user changes it (`changed`) and until
// `keepSeed`. `found`: the last detected layout, kept while the next folder is read.
export function useFolderLayout(path: string) {
  const qc = useQueryClient();
  const [detecting, setDetecting] = useState(false);
  const [how, setHow] = useState<FolderChange>("typed");

  const folder = path.trim();
  const checked = useDebounced(folder, how === "picked" ? 0 : TYPING_PAUSE_MS);
  const query = useQuery({
    queryKey: keys.folderLayout(checked),
    queryFn: () => detectFolderLayout(checked),
    // Not before the pause: the debounced value still holds the folder from before the change.
    enabled: detecting && checked !== "" && checked === folder,
    placeholderData: keepPreviousData,
    // A folder's contents change under the form: one typed again is read again, never served from cache.
    staleTime: 0,
  });
  const settled = checked === folder && !query.isPlaceholderData && !query.isFetching;

  const check = ((): FolderCheck => {
    if (!detecting) return { state: "seed" };
    if (folder === "") return { state: "blank" };
    if (!settled) return { state: "reading" };
    if (query.isError) return { state: "failed", error: query.error };
    const layout = query.data;
    if (!layout) return { state: "reading" };
    return layout.kind === "detected" ? { state: "detected", layout } : { state: "refused", layout };
  })();
  const latest = detecting ? query.data : undefined;
  const found = latest?.kind === "detected" ? latest : undefined;

  const changed = useCallback(
    (value: string, change: FolderChange) => {
      setHow(change);
      setDetecting(true);
      // Browsing the same folder again reads it again: its contents may have changed since.
      if (change === "picked") void qc.invalidateQueries({ queryKey: keys.folderLayout(value.trim()) });
    },
    [qc],
  );
  const keepSeed = useCallback(() => setDetecting(false), []);

  return { check, found, changed, keepSeed };
}
