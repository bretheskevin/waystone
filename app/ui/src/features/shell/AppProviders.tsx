import type { ReactNode } from "react";
import { SyncProvider } from "@/features/sync/SyncProvider";
import { SelectionProvider } from "./selection";

export function AppProviders({ children }: { children: ReactNode }) {
  return (
    <SyncProvider>
      <SelectionProvider>{children}</SelectionProvider>
    </SyncProvider>
  );
}
