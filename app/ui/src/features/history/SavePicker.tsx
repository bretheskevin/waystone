import { useId } from "react";
import { Label } from "@/components/ui/label";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import type { Target } from "@/lib/types";

type Props = {
  targets: Target[];
  targetId: number | null;
  onTarget: (id: number) => void;
  saves: { key: string; label: string }[];
  saveKey: string | null;
  onSave: (key: string) => void;
};

export function SavePicker({ targets, targetId, onTarget, saves, saveKey, onSave }: Props) {
  const id = useId();
  return (
    <div className="flex items-end gap-4 px-7 pb-4">
      <div className="flex flex-col gap-2">
        <Label htmlFor={`${id}-source`}>Source</Label>
        <Select value={targetId?.toString() ?? ""} onValueChange={(v) => onTarget(Number(v))}>
          <SelectTrigger id={`${id}-source`} className="w-[200px]">
            <SelectValue placeholder="Choose a source" />
          </SelectTrigger>
          <SelectContent>
            {targets.map((t) => (
              <SelectItem key={t.id} value={t.id.toString()}>
                {t.name}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      </div>
      <div className="flex flex-col gap-2">
        <Label htmlFor={`${id}-save`}>Save</Label>
        <Select value={saveKey ?? ""} onValueChange={onSave} disabled={saves.length === 0}>
          <SelectTrigger id={`${id}-save`} className="w-[320px]">
            <SelectValue placeholder={saves.length ? "Choose a save" : "No saves"} />
          </SelectTrigger>
          <SelectContent>
            {saves.map((s) => (
              <SelectItem key={s.key} value={s.key}>
                {s.label}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      </div>
    </div>
  );
}
