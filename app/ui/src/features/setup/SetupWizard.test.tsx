import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { mockApi, resetApi } from "@/test/api-mock";
import { renderWithClient } from "@/test/render";
import { SetupWizard } from "./SetupWizard";

vi.mock("@/lib/api", async () => (await import("@/test/api-mock")).apiModule);

beforeEach(() => {
  resetApi();
  onDone.mockReset();
});

const onDone = vi.fn();

function renderWizard() {
  return renderWithClient(<SetupWizard onDone={onDone} />);
}

describe("SetupWizard", () => {
  it("sets up an anonymous WebDAV server without a username or password", async () => {
    const user = userEvent.setup();
    renderWizard();

    await user.type(screen.getByLabelText("Server URL"), "http://192.168.1.20:5000");
    await user.click(screen.getByRole("button", { name: "Connect" }));

    await waitFor(() =>
      expect(mockApi.setup).toHaveBeenCalledWith({
        serverUrl: "http://192.168.1.20:5000",
        username: "",
        webdavPassword: "",
      }),
    );
  });

  it("submits the server and login in one step, with no encryption step, then opens the library", async () => {
    const user = userEvent.setup();
    renderWizard();

    await user.type(screen.getByLabelText("Server URL"), "https://dav.example.test/waystone");
    await user.type(screen.getByLabelText("WebDAV username"), "player");
    await user.type(screen.getByLabelText("WebDAV password"), "secret");
    await user.click(screen.getByRole("button", { name: "Connect" }));

    await waitFor(() => expect(onDone).toHaveBeenCalled());
    expect(mockApi.checkServerUrl).toHaveBeenCalledWith("https://dav.example.test/waystone");
    expect(mockApi.setup).toHaveBeenCalledWith({
      serverUrl: "https://dav.example.test/waystone",
      username: "player",
      webdavPassword: "secret",
    });
    expect(screen.queryByText(/encrypt/i)).not.toBeInTheDocument();
    expect(screen.queryByText(/passphrase/i)).not.toBeInTheDocument();
  });

  it("stays on the form with the backend's message when the login is refused", async () => {
    const user = userEvent.setup();
    mockApi.setup.mockRejectedValue({ code: "failed", message: "PROPFIND / returned 401 Unauthorized" });
    renderWizard();

    await user.type(screen.getByLabelText("Server URL"), "https://dav.example.test");
    await user.click(screen.getByRole("button", { name: "Connect" }));

    expect(await screen.findByRole("alert")).toHaveTextContent("PROPFIND / returned 401 Unauthorized");
    expect(onDone).not.toHaveBeenCalled();
    expect(screen.getByLabelText("Server URL")).toBeInTheDocument();
  });

  it("stays on the first step with the backend's message when the URL is refused", async () => {
    const user = userEvent.setup();
    mockApi.checkServerUrl.mockRejectedValue({
      code: "invalid",
      message: "Server URL must start with http:// or https://",
    });
    renderWizard();

    await user.type(screen.getByLabelText("Server URL"), "dav.example.test");
    await user.click(screen.getByRole("button", { name: "Connect" }));

    expect(await screen.findByRole("alert")).toHaveTextContent("Server URL must start with http:// or https://");
    expect(mockApi.checkServerUrl).toHaveBeenCalledWith("dav.example.test");
    expect(mockApi.setup).not.toHaveBeenCalled();
  });
});
