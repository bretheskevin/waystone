import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { Toaster } from "@/components/ui/sonner";
import { TooltipProvider } from "@/components/ui/tooltip";
import { AppProviders } from "@/features/shell/AppProviders";
import { logUi } from "@/lib/api";
import App from "./App";
import "./index.css";

window.addEventListener("error", (e) => {
  logUi("error", `uncaught: ${e.message} at ${e.filename}:${e.lineno}:${e.colno}`);
});
// Never throws itself: a reason JSON cannot encode (a cycle, a BigInt) falls back to String().
function describeReason(reason: unknown): string {
  if (reason instanceof Error) return reason.stack ?? reason.message;
  try {
    return JSON.stringify(reason);
  } catch {
    return String(reason);
  }
}

window.addEventListener("unhandledrejection", (e) => {
  logUi("error", `unhandled rejection: ${describeReason(e.reason)}`);
});

const client = new QueryClient({
  defaultOptions: {
    queries: { retry: false, refetchOnWindowFocus: false, staleTime: 30_000 },
    mutations: { retry: false },
  },
});

const root = document.getElementById("root");
if (!root) throw new Error("index.html has no #root element");

createRoot(root).render(
  <StrictMode>
    <QueryClientProvider client={client}>
      <TooltipProvider>
        <AppProviders>
          <App />
          <Toaster position="bottom-right" />
        </AppProviders>
      </TooltipProvider>
    </QueryClientProvider>
  </StrictMode>,
);
