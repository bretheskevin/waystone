import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { errorMessage } from "@/lib/errors";
import { useCatalog } from "@/lib/queries";
import type { Target } from "@/lib/types";
import { AddSource } from "./AddSource";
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
