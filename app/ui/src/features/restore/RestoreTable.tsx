import type { ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";

export type Column<T> = { header: string; cell: (item: T) => ReactNode; className?: string };

type Props<T> = {
  columns: Column<T>[];
  rows: T[];
  rowKey: (item: T) => string;
  busy: boolean;
  onRestore: (item: T) => void;
};

// One restorable version per row, with its Restore button last.
export function RestoreTable<T>({ columns, rows, rowKey, busy, onRestore }: Props<T>) {
  return (
    <table className="w-full text-left text-caption">
      <thead className="text-muted-foreground">
        <tr className="border-b border-border">
          {columns.map((c) => (
            <th key={c.header} className={cn("py-2 font-normal", c.className)}>
              {c.header}
            </th>
          ))}
          <th className="py-2" />
        </tr>
      </thead>
      <tbody>
        {rows.map((item) => (
          <tr key={rowKey(item)} className="border-b border-border">
            {columns.map((c) => (
              <td key={c.header} className={cn("py-2", c.className)}>
                {c.cell(item)}
              </td>
            ))}
            <td className="py-2 text-right">
              <Button variant="outline" size="sm" disabled={busy} onClick={() => onRestore(item)}>
                Restore
              </Button>
            </td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}
