import type { ReactNode } from "react";
import { SyncEvents } from "@/features/sync/SyncEvents";

export function AppProviders({ children }: { children: ReactNode }) {
  return (
    <>
      <SyncEvents />
      {children}
    </>
  );
}
