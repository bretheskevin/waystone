import type { ReactNode } from "react";
import { SyncEvents } from "@/features/sync/SyncEvents";
import { WindowFocusRefresh } from "./WindowFocusRefresh";

export function AppProviders({ children }: { children: ReactNode }) {
  return (
    <>
      <SyncEvents />
      <WindowFocusRefresh />
      {children}
    </>
  );
}
