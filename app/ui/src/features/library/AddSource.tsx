import { useState } from "react";
import { logUi } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { useDetected } from "@/lib/queries";
import type { DetectedSource, SourceCatalog } from "@/lib/types";
import { DetectedList } from "./DetectedList";
import { EmulatorAppPicker } from "./EmulatorAppPicker";
import { SourceForm } from "./SourceForm";

type Props = { catalog: SourceCatalog; onDone: () => void };

// Lives inside the dialog content, so what was picked resets each time the dialog opens.
export function AddSource({ catalog, onDone }: Props) {
  const detected = useDetected();
  const [initial, setInitial] = useState<DetectedSource>();
  const [seed, setSeed] = useState(0);

  const choose = (d: DetectedSource) => {
    logUi("info", `detect: picked ${d.emulator} (${d.origin})`);
    setInitial(d);
    setSeed((s) => s + 1);
  };

  const rescan = () => {
    logUi("info", "detect: rescan");
    detected.refetch();
  };

  return (
    <>
      <DetectedList
        items={detected.data ?? []}
        rescanning={detected.isFetching}
        error={detected.isError ? errorMessage(detected.error) : null}
        onPick={choose}
        onRescan={rescan}
      />
      {/* Remounted with the form: a rejected app's error never outlives the next pick. */}
      <EmulatorAppPicker key={`picker-${seed}`} onDetected={choose} />
      <SourceForm key={`form-${seed}`} catalog={catalog} target={null} initial={initial} onDone={onDone} />
    </>
  );
}
