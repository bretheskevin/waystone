import type { ReactNode } from "react";
import { Label } from "@/components/ui/label";

type Props = { id: string; label: string; hint?: string; children: ReactNode };

// A labelled form control, with an optional muted line under it.
export function Field({ id, label, hint, children }: Props) {
  return (
    <div className="flex flex-col gap-2">
      <Label htmlFor={id}>{label}</Label>
      {children}
      {hint && <span className="text-caption text-muted-foreground">{hint}</span>}
    </div>
  );
}
