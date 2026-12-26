import { act, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { useSyncStore } from "@/features/sync/syncStore";
import { mockApi, resetApi } from "@/test/api-mock";
import { renderWithClient } from "@/test/render";
import { UpdateSection } from "./UpdateSection";

vi.mock("@/lib/api", async () => (await import("@/test/api-mock")).apiModule);

beforeEach(() => {
  resetApi();
  mockApi.checkUpdate.mockResolvedValue({ available: true, currentVersion: "0.8.0", version: "0.9.0", notes: null });
});

async function checkForUpdate() {
  const user = userEvent.setup();
  const { unmount } = renderWithClient(<UpdateSection version="0.8.0" />);
  await user.click(screen.getByRole("button", { name: "Check for updates" }));
  return { user, unmount, install: await screen.findByRole("button", { name: "Install and restart" }) };
}

describe("UpdateSection", () => {
  it("installs the update and restarts", async () => {
    const { user, install } = await checkForUpdate();
    await user.click(install);

    expect(mockApi.installUpdate).toHaveBeenCalled();
    await waitFor(() => expect(mockApi.relaunch).toHaveBeenCalled());
  });

  it("offers no restart while a sync runs, which the restart would cut off", async () => {
    const { install } = await checkForUpdate();
    act(() => useSyncStore.setState({ run: { total: 3, item: null, cancelling: false } }));

    expect(install).toBeDisabled();
  });

  it("waits for a sync started during the download before it restarts, even from another screen", async () => {
    let finishDownload = () => {};
    mockApi.installUpdate.mockReturnValue(new Promise<void>((resolve) => (finishDownload = resolve)));
    const { user, unmount, install } = await checkForUpdate();
    await user.click(install);

    act(() => useSyncStore.setState({ run: { total: 3, item: null, cancelling: false } }));
    await act(async () => finishDownload());

    expect(await screen.findByText(/restarts when the running sync or restore finishes/)).toBeInTheDocument();
    expect(mockApi.relaunch).not.toHaveBeenCalled();

    unmount();
    act(() => useSyncStore.setState({ run: null }));
    await waitFor(() => expect(mockApi.relaunch).toHaveBeenCalledTimes(1));
  });
});
