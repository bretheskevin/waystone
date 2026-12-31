import { Field } from "@/components/Field";
import { FormError } from "@/components/FormError";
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
  // Under the input: what the folder holds (muted), or why it is refused.
  hint?: string;
  error?: string;
};

// A folder path, typed or picked with the system folder dialog.
export function FolderField({ id, label, value, onChange, hint, error }: Props) {
  const pick = async () => {
    try {
      const path = await api.pickFolder();
      if (path) onChange(path, "picked");
    } catch (err) {
      reportFailure("folder picker", err);
    }
  };
  return (
    <Field id={id} label={label} hint={hint}>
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
      <FormError message={error ?? null} />
    </Field>
  );
}
