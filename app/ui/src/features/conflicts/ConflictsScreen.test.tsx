import { act, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { useSyncStore } from "@/features/sync/syncStore";
import type { ConflictEntry } from "@/lib/types";
import { mockApi, resetApi, settings } from "@/test/api-mock";
import { renderWithClient } from "@/test/render";
import { ConflictsScreen } from "./ConflictsScreen";

vi.mock("@/lib/api", async () => (await import("@/test/api-mock")).apiModule);

const conflict: ConflictEntry = {
  targetId: 1,
  label: "Animal Crossing",
  saveKey: "01006F8002326000",
  local: { hash: "aaaa1111bbbb2222", mtime: "2026-12-25T10:00:00Z", deviceId: "desk-pc" },
  remote: { hash: "cccc3333dddd4444", mtime: "2026-12-24T09:00:00Z", deviceId: "switch-oled" },
  remoteHash: "cccc3333dddd4444",
  headMtime: "2026-12-24T09:00:00Z",
};

beforeEach(() => {
  resetApi();
  mockApi.scanConflicts.mockResolvedValue({ conflicts: [conflict], error: null });
});

describe("ConflictsScreen", () => {
  it("asks to confirm before keeping the other device's save", async () => {
    const user = userEvent.setup();
    renderWithClient(<ConflictsScreen />);

    await user.click(await screen.findByRole("button", { name: "Keep switch-oled's" }));
    expect(mockApi.resolveConflict).not.toHaveBeenCalled();

    const dialog = await screen.findByRole("alertdialog");
    expect(dialog).toHaveTextContent("switch-oled");
    expect(dialog).toHaveTextContent("A snapshot of it is kept first.");
    await user.click(screen.getByRole("button", { name: "Replace this PC's save" }));

    await waitFor(() =>
      expect(mockApi.resolveConflict).toHaveBeenCalledWith({
        targetId: 1,
        groupKey: "01006F8002326000",
        keep: "remote",
        remoteHash: "cccc3333dddd4444",
        headMtime: "2026-12-24T09:00:00Z",
      }),
    );
  });

  it("promises no snapshot when safety snapshots are turned off", async () => {
    const user = userEvent.setup();
    mockApi.getSettings.mockResolvedValue(settings({ safetyBackup: false }));
    renderWithClient(<ConflictsScreen />);

    await user.click(await screen.findByRole("button", { name: "Keep switch-oled's" }));

    expect(await screen.findByRole("alertdialog")).not.toHaveTextContent("snapshot");
  });

  it("shows a generated device id by its first 8 characters", async () => {
    mockApi.scanConflicts.mockResolvedValue({
      conflicts: [{ ...conflict, remote: { ...conflict.remote, deviceId: "34aa6a7c-1f2e-4d5b-9c8a-0123456789ab" } }],
      error: null,
    });
    renderWithClient(<ConflictsScreen />);

    expect(await screen.findByRole("button", { name: "Keep 34aa6a7c's" })).toBeInTheDocument();
  });

  it("keeps this PC's save without a confirmation", async () => {
    const user = userEvent.setup();
    renderWithClient(<ConflictsScreen />);

    await user.click(await screen.findByRole("button", { name: "Keep this PC's" }));

    await waitFor(() =>
      expect(mockApi.resolveConflict).toHaveBeenCalledWith(expect.objectContaining({ keep: "local" })),
    );
  });

  it("offers neither choice while a sync runs, since both write the save", async () => {
    renderWithClient(<ConflictsScreen />);
    act(() => useSyncStore.setState({ run: { total: 3, item: null, cancelling: false } }));

    expect(await screen.findByRole("button", { name: "Keep this PC's" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Keep switch-oled's" })).toBeDisabled();
  });
});
