import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, renderHook, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { foundLayout, mockApi, resetApi } from "@/test/api-mock";
import { useFolderLayout } from "./useFolderLayout";

vi.mock("@/lib/api", async () => (await import("@/test/api-mock")).apiModule);

describe("useFolderLayout", () => {
  beforeEach(() => resetApi());

  it("reads a folder typed again, though the app keeps query results fresh for 30 s", async () => {
    const client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: 30_000 } } });
    const wrapper = ({ children }: { children: ReactNode }) => (
      <QueryClientProvider client={client}>{children}</QueryClientProvider>
    );
    mockApi.detectFolderLayout
      .mockResolvedValueOnce({ kind: "empty" })
      .mockResolvedValueOnce({ kind: "missing" })
      .mockResolvedValueOnce(foundLayout("jksv", ["switch"]));
    const { result, rerender } = renderHook(({ path }) => useFolderLayout(path), {
      wrapper,
      initialProps: { path: "" },
    });
    const typeFolder = async (path: string, state: string) => {
      act(() => result.current.changed(path, "typed"));
      rerender({ path });
      await waitFor(() => expect(result.current.check.state).toBe(state));
    };

    await typeFolder("/media/sd", "refused");
    await typeFolder("/media/other", "refused");
    await typeFolder("/media/sd", "detected");

    expect(result.current.found?.adapter).toBe("jksv");
    expect(mockApi.detectFolderLayout).toHaveBeenCalledTimes(3);
  });
});
