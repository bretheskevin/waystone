import { toast } from "sonner";
import { Field } from "@/components/Field";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { api, logUi } from "@/lib/api";
import { errorMessage } from "@/lib/errors";

type Props = { id: string; label: string; value: string; onChange: (v: string) => void };

// A folder path, typed or picked with the system folder dialog.
export function FolderField({ id, label, value, onChange }: Props) {
  const pick = async () => {
    try {
      const path = await api.pickFolder();
      if (path) onChange(path);
    } catch (err) {
      logUi("error", `folder picker failed: ${errorMessage(err)}`);
      toast.error(errorMessage(err));
    }
  };
  return (
    <Field id={id} label={label}>
      <div className="flex gap-2">
        <Input id={id} value={value} onChange={(e) => onChange(e.target.value)} className="font-mono text-caption" />
        <Button type="button" variant="outline" onClick={pick}>
          Browse
        </Button>
      </div>
    </Field>
  );
}
