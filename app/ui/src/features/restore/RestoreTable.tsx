import { useState, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";

export type Column<T> = {
  header: string;
  cell: (item: T) => ReactNode;
  className?: string;
};

type Props<T> = {
  columns: Column<T>[];
  rows: T[];
  rowKey: (item: T) => string;
  busy: boolean;
  onRestore: (item: T) => void;
};

const PAGE = 10;

// One restorable version per row, with its Restore button last; the newest ten first.
export function RestoreTable<T>({ columns, rows, rowKey, busy, onRestore }: Props<T>) {
  const [shown, setShown] = useState(PAGE);
  return (
    <div className="flex flex-col items-start gap-4">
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
          {rows.slice(0, shown).map((item) => (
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
      {rows.length > shown && (
        <Button variant="outline" size="sm" onClick={() => setShown((n) => n + PAGE)}>
          Show more
        </Button>
      )}
    </div>
  );
}
