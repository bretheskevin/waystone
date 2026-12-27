import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { mockApi, resetApi } from "@/test/api-mock";
import { renderWithClient } from "@/test/render";
import { UnlockScreen } from "./UnlockScreen";

vi.mock("@/lib/api", async () => (await import("@/test/api-mock")).apiModule);

beforeEach(() => resetApi());

describe("UnlockScreen", () => {
  it("accepts an empty WebDAV password, as setup does", async () => {
    const user = userEvent.setup();
    const onUnlocked = vi.fn();
    mockApi.unlockInfo.mockResolvedValue({ encrypted: false, needsWebdavPassword: true, offline: null });
    renderWithClient(<UnlockScreen serverUrl="http://nas.local/dav" offline={null} onUnlocked={onUnlocked} />);

    await screen.findByLabelText("WebDAV password");
    await user.click(screen.getByRole("button", { name: "Unlock" }));

    await waitFor(() => expect(onUnlocked).toHaveBeenCalled());
    expect(mockApi.unlock).toHaveBeenCalledWith({ secret: null, webdavPassword: "", recovery: false });
  });

  it("shows the server without the credentials its URL may carry", async () => {
    mockApi.unlockInfo.mockResolvedValue({ encrypted: true, needsWebdavPassword: false, offline: null });
    renderWithClient(
      <UnlockScreen serverUrl="https://bob:hunter2@dav.example.test/waystone" offline={null} onUnlocked={vi.fn()} />,
    );

    expect(await screen.findByText("dav.example.test/waystone")).toBeInTheDocument();
    expect(screen.queryByText(/hunter2/)).not.toBeInTheDocument();
  });
});
