import type { QueryClient } from "@tanstack/react-query";
import { useSyncStore } from "@/features/sync/syncStore";

// A restart would cut a running sync, conflict resolution or restore off mid-write.
export function isWriting(qc: QueryClient): boolean {
  return useSyncStore.getState().run !== null || qc.isMutating() > 0;
}

// Resolves once nothing writes saves; keeps waiting after the component that asked unmounts.
export function whenIdle(qc: QueryClient): Promise<void> {
  return new Promise((resolve) => {
    const offs: (() => void)[] = [];
    const check = () => {
      if (isWriting(qc)) return;
      offs.forEach((off) => off());
      resolve();
    };
    offs.push(useSyncStore.subscribe(check), qc.getMutationCache().subscribe(check));
    check();
  });
}
