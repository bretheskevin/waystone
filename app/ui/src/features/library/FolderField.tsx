import type { ReactNode } from "react";
import { Field } from "@/components/Field";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { api } from "@/lib/api";
import { reportFailure } from "@/lib/notify";

export type FolderChange = "typed" | "picked";

type Props = {
  id: string;
  label: string;
  value: string;
  onChange: (v: string, how: FolderChange) => void;
  // Shown under the input (what the folder holds, or why it is refused).
  hint?: ReactNode;
};

// A folder path, typed or picked with the system folder dialog.
export function FolderField({ id, label, value, onChange, hint }: Props) {
  const pick = async () => {
    try {
      const path = await api.pickFolder();
      if (path) onChange(path, "picked");
    } catch (err) {
      reportFailure("folder picker", err);
    }
  };
  return (
    <Field id={id} label={label}>
      <div className="flex gap-2">
        <Input
          id={id}
          value={value}
          onChange={(e) => onChange(e.target.value, "typed")}
          className="font-mono text-caption"
        />
        <Button type="button" variant="outline" onClick={pick}>
          Browse
        </Button>
      </div>
      {hint}
    </Field>
  );
}
