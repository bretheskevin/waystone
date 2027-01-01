import type { ReactNode } from "react";
import { Brand } from "./Brand";

// A full-page step centered under the brand (setup's server and user steps).
export function BrandedPage({ children }: { children: ReactNode }) {
  return (
    <div className="flex h-full items-center justify-center overflow-y-auto p-8">
      <div className="flex w-full max-w-[440px] flex-col gap-6">
        <Brand />
        {children}
      </div>
    </div>
  );
}
