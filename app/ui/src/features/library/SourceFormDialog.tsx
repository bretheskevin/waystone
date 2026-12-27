import { useState } from "react";
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { logUi } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { useCatalog, useDetected } from "@/lib/queries";
import type { DetectedSource, SourceCatalog, Target } from "@/lib/types";
import { DetectedList } from "./DetectedList";
import { EmulatorAppPicker } from "./EmulatorAppPicker";
import { SourceForm } from "./SourceForm";

type Props = { open: boolean; target: Target | null; onOpenChange: (open: boolean) => void };

export function SourceFormDialog({ open, target, onOpenChange }: Props) {
  const catalog = useCatalog();
  const onDone = () => onOpenChange(false);

  const body = () => {
    if (!catalog.data) {
      return <p className="text-muted-foreground">{catalog.isError ? errorMessage(catalog.error) : "Loading"}</p>;
    }
    if (target) return <SourceForm key={target.id} catalog={catalog.data} target={target} onDone={onDone} />;
    return <AddSource catalog={catalog.data} onDone={onDone} />;
  };

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-h-[85vh] overflow-y-auto sm:max-w-[520px]">
        <DialogHeader>
          <DialogTitle>{target ? `Edit ${target.name}` : "Add source"}</DialogTitle>
          <DialogDescription>A source is a folder on this PC where a console tool or emulator keeps its saves.</DialogDescription>
        </DialogHeader>
        {body()}
      </DialogContent>
    </Dialog>
  );
}

// Lives inside the dialog content, so what was picked resets each time the dialog opens.
function AddSource({ catalog, onDone }: { catalog: SourceCatalog; onDone: () => void }) {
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
      <EmulatorAppPicker onDetected={choose} />
      <SourceForm key={seed} catalog={catalog} target={null} initial={initial} onDone={onDone} />
    </>
  );
}
