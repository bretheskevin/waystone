import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ConflictEntry } from "@/lib/types";
import { mockApi, resetApi } from "@/test/api-mock";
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

  it("keeps this PC's save without a confirmation", async () => {
    const user = userEvent.setup();
    renderWithClient(<ConflictsScreen />);

    await user.click(await screen.findByRole("button", { name: "Keep this PC's" }));

    await waitFor(() =>
      expect(mockApi.resolveConflict).toHaveBeenCalledWith(expect.objectContaining({ keep: "local" })),
    );
  });
});
