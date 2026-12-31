import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { useSyncStore } from "@/features/sync/syncStore";
import type { HistoryView } from "@/lib/types";
import { mockApi, resetApi } from "@/test/api-mock";
import { renderWithClient } from "@/test/render";
import { HistoryScreen } from "./HistoryScreen";

vi.mock("@/lib/api", async () => (await import("@/test/api-mock")).apiModule);

const version: HistoryView = {
  targetId: 1,
  saveKey: "gba/EMERALD/battery",
  label: "Pokémon Emerald (battery)",
  timestamp: "20261224T180200Z",
  deviceId: "switch-oled",
  hash: "cccc3333dddd4444",
  mtime: "2026-12-24T18:02:00Z",
};

beforeEach(() => {
  resetApi();
  mockApi.loadHistory.mockResolvedValue([version]);
});

describe("HistoryScreen", () => {
  it("restores a version once it is confirmed", async () => {
    const user = userEvent.setup();
    renderWithClient(<HistoryScreen />);

    await user.click(await screen.findByRole("button", { name: "Restore" }));
    expect(mockApi.restoreHistory).not.toHaveBeenCalled();
    await user.click(within(await screen.findByRole("alertdialog")).getByRole("button", { name: "Restore" }));

    await waitFor(() => expect(mockApi.restoreHistory).toHaveBeenCalledWith(1, "gba/EMERALD/battery", "cccc3333dddd4444"));
  });

  it("lists ten versions, then the rest on Show more", async () => {
    const user = userEvent.setup();
    mockApi.loadHistory.mockResolvedValue(
      Array.from({ length: 12 }, (_, i) => ({ ...version, hash: `${i}`.padStart(16, "0") })),
    );
    renderWithClient(<HistoryScreen />);

    expect(await screen.findAllByRole("button", { name: "Restore" })).toHaveLength(10);
    await user.click(screen.getByRole("button", { name: "Show more" }));

    expect(screen.getAllByRole("button", { name: "Restore" })).toHaveLength(12);
    expect(screen.queryByRole("button", { name: "Show more" })).not.toBeInTheDocument();
  });

  it("offers no restore while a sync runs, since both write the save", async () => {
    renderWithClient(<HistoryScreen />);
    const restore = await screen.findByRole("button", { name: "Restore" });
    act(() => useSyncStore.setState({ run: { total: 3, item: null, cancelling: false } }));

    expect(restore).toBeDisabled();
  });
});
