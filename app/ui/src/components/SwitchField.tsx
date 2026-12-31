import type { ReactElement } from "react";
import { Label } from "@/components/ui/label";
import { Switch } from "@/components/ui/switch";

type Props = {
  id: string;
  label: string;
  hint: string;
  checked: boolean;
  onCheckedChange: (checked: boolean) => void;
};

// A labelled switch, with a muted line explaining it.
export function SwitchField({ id, label, hint, checked, onCheckedChange }: Props): ReactElement {
  return (
    <div className="flex items-start gap-3">
      <Switch id={id} checked={checked} onCheckedChange={onCheckedChange} className="mt-0.5" />
      <div className="flex flex-col gap-1">
        <Label htmlFor={id}>{label}</Label>
        <span className="text-caption text-muted-foreground">{hint}</span>
      </div>
    </div>
  );
}
