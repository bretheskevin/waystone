import { useId } from "react";
import { Field } from "@/components/Field";
import { OptionSelect } from "@/components/OptionSelect";
import type { SaveScope, ScopedItem } from "./useSaveScope";

export function SavePicker<T extends ScopedItem>({ scope }: { scope: SaveScope<T> }) {
  const id = useId();
  const sources = scope.targets.map((t) => ({ value: t.id.toString(), label: t.name }));
  const saves = scope.saves.map((s) => ({ value: s.key, label: s.label }));
  return (
    <div className="flex items-end gap-4 px-6 pb-4">
      <Field id={`${id}-source`} label="Source">
        <OptionSelect
          id={`${id}-source`}
          value={scope.targetId?.toString() ?? ""}
          onChange={(v) => scope.setTarget(Number(v))}
          options={sources}
          placeholder="Choose a source"
          className="w-[200px]"
        />
      </Field>
      <Field id={`${id}-save`} label="Save">
        <OptionSelect
          id={`${id}-save`}
          value={scope.saveKey ?? ""}
          onChange={scope.setSave}
          options={saves}
          placeholder={saves.length ? "Choose a save" : "No saves"}
          className="w-[320px]"
        />
      </Field>
    </div>
  );
}
