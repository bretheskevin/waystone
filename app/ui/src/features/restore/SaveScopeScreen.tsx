import type { ReactNode } from "react";
import { PageHeader } from "@/components/PageHeader";
import { errorMessage } from "@/lib/errors";
import { SavePicker } from "./SavePicker";
import type { SaveScope, ScopedItem } from "./useSaveScope";

type Props<T extends ScopedItem> = {
  title: string;
  description: string;
  scope: SaveScope<T>;
  loadingText: string;
  emptyText: string;
  children: ReactNode;
};

// History and Snapshots: pick a source and a save, then list what can be restored.
export function SaveScopeScreen<T extends ScopedItem>({ title, description, scope, loadingText, emptyText, children }: Props<T>) {
  const body = () => {
    if (scope.query.isError) return <p className="text-destructive">{errorMessage(scope.query.error)}</p>;
    if (scope.query.isPending && scope.targetId != null) return <p className="text-muted-foreground">{loadingText}</p>;
    if (scope.rows.length === 0) return <p className="text-muted-foreground">{emptyText}</p>;
    return children;
  };

  return (
    <div className="flex h-full min-h-0 flex-col">
      <PageHeader title={title} description={description} />
      <SavePicker scope={scope} />
      <div className="min-h-0 flex-1 overflow-y-auto border-t border-border px-6 py-4">{body()}</div>
    </div>
  );
}
