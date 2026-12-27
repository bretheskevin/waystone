import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { mockApi, resetApi } from "@/test/api-mock";
import { renderWithClient } from "@/test/render";
import { SetupWizard } from "./SetupWizard";

vi.mock("@/lib/api", async () => (await import("@/test/api-mock")).apiModule);

beforeEach(() => resetApi());

function renderWizard() {
  return renderWithClient(<SetupWizard onDone={() => {}} onVaultExists={() => {}} />);
}

describe("SetupWizard", () => {
  it("sets up an anonymous WebDAV server without a username or password", async () => {
    const user = userEvent.setup();
    renderWizard();

    await user.type(screen.getByLabelText("Server URL"), "http://192.168.1.20:5000");
    await user.click(screen.getByRole("button", { name: "Continue" }));
    await user.click(await screen.findByRole("button", { name: "Set up" }));

    await waitFor(() =>
      expect(mockApi.setup).toHaveBeenCalledWith({
        serverUrl: "http://192.168.1.20:5000",
        username: "",
        password: "",
        passphrase: null,
      }),
    );
  });

  it("stays on the first step with the backend's message when the URL is refused", async () => {
    const user = userEvent.setup();
    mockApi.checkServerUrl.mockRejectedValue({
      code: "invalid",
      message: "Server URL must start with http:// or https://",
    });
    renderWizard();

    await user.type(screen.getByLabelText("Server URL"), "dav.example.test");
    await user.click(screen.getByRole("button", { name: "Continue" }));

    expect(await screen.findByRole("alert")).toHaveTextContent("Server URL must start with http:// or https://");
    expect(mockApi.checkServerUrl).toHaveBeenCalledWith("dav.example.test");
    expect(screen.queryByRole("button", { name: "Set up" })).not.toBeInTheDocument();
  });
});
