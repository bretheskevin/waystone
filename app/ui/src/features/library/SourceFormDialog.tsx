import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { errorMessage } from "@/lib/errors";
import { useCatalog } from "@/lib/queries";
import type { Target } from "@/lib/types";
import { SourceForm } from "./SourceForm";

type Props = { open: boolean; target: Target | null; onOpenChange: (open: boolean) => void };

export function SourceFormDialog({ open, target, onOpenChange }: Props) {
  const catalog = useCatalog();
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="sm:max-w-[480px]">
        <DialogHeader>
          <DialogTitle>{target ? `Edit ${target.name}` : "Add source"}</DialogTitle>
          <DialogDescription>A source is a folder on this PC where a console tool or emulator keeps its saves.</DialogDescription>
        </DialogHeader>
        {catalog.data ? (
          <SourceForm
            key={target?.id ?? "new"}
            catalog={catalog.data}
            target={target}
            onDone={() => onOpenChange(false)}
          />
        ) : (
          <p className="text-muted-foreground">{catalog.isError ? errorMessage(catalog.error) : "Loading"}</p>
        )}
      </DialogContent>
    </Dialog>
  );
}
