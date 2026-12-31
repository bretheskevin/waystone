import { beforeEach, describe, expect, it, vi } from "vitest";
import { mockApi, resetApi } from "@/test/api-mock";
import { useSyncStore } from "./syncStore";

vi.mock("@/lib/api", async () => (await import("@/test/api-mock")).apiModule);
vi.mock("sonner", () => ({ toast: { error: vi.fn() } }));

const store = () => useSyncStore.getState();

beforeEach(() => {
  resetApi();
  useSyncStore.setState({ run: null });
});

describe("syncStore", () => {
  it("ignores a second start while a run is in progress, keeping its progress", () => {
    store().start({ kind: "all" }, "sync");
    store().started(3);
    store().progressed({ index: 1, total: 3, name: "Hades", phase: "pushing" });

    store().start({ kind: "save", id: 0, groupKey: "k" }, "push");

    expect(mockApi.startSync).toHaveBeenCalledTimes(1);
    expect(store().run).toEqual({ total: 3, item: { index: 1, total: 3, name: "Hades", phase: "pushing" }, cancelling: false });
  });

  it("keeps a cancel asked for before the run reported its size", () => {
    store().start({ kind: "all" }, "sync");
    store().cancel();

    store().started(4);

    expect(store().run).toEqual({ total: 4, item: null, cancelling: true });
  });

  it("clears the strip when the backend refuses to start", async () => {
    mockApi.startSync.mockRejectedValue({ code: "locked", message: "Sign in to Waystone first." });

    store().start({ kind: "all" }, "sync");

    await vi.waitFor(() => expect(store().run).toBeNull());
  });
});
