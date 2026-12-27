import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render } from "@testing-library/react";
import type { ReactElement } from "react";
import { TooltipProvider } from "@/components/ui/tooltip";
import { useDetectedBanner } from "@/features/library/detectedBannerStore";
import { AppProviders } from "@/features/shell/AppProviders";
import { useSelection } from "@/features/shell/selection";
import { useSyncStore } from "@/features/sync/syncStore";

export function renderWithClient(ui: ReactElement) {
  useSelection.setState({ selected: null });
  useSyncStore.setState({ run: null });
  useDetectedBanner.setState({ dismissed: false });
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } });
  return render(
    <QueryClientProvider client={client}>
      <TooltipProvider>
        <AppProviders>{ui}</AppProviders>
      </TooltipProvider>
    </QueryClientProvider>,
  );
}
