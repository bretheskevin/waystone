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
const USER_STEP = "Who's playing?";

async function connect() {
  const user = userEvent.setup();
  await user.type(screen.getByLabelText("Server URL"), "https://dav.example.test");
  await user.click(screen.getByRole("button", { name: "Connect" }));
  await screen.findByRole("heading", { name: USER_STEP });
  return user;
}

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

  it("submits the server and login in one step, with no encryption step, then asks who is playing", async () => {
    const user = userEvent.setup();
    renderWizard();

    await user.type(screen.getByLabelText("Server URL"), "https://dav.example.test/waystone");
    await user.type(screen.getByLabelText("WebDAV username"), "player");
    await user.type(screen.getByLabelText("WebDAV password"), "secret");
    await user.click(screen.getByRole("button", { name: "Connect" }));

    expect(await screen.findByRole("heading", { name: USER_STEP })).toBeInTheDocument();
    expect(onDone).not.toHaveBeenCalled();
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

  it("joins an existing user picked in the list, then opens the library", async () => {
    renderWizard();
    const user = await connect();

    await user.click(await screen.findByRole("radio", { name: "Bob" }));
    await user.click(screen.getByRole("button", { name: "Continue" }));

    await waitFor(() => expect(onDone).toHaveBeenCalled());
    expect(mockApi.listUsers).toHaveBeenCalled();
    expect(mockApi.chooseUser).toHaveBeenCalledWith("Bob");
  });

  it("creates a new user from the typed name", async () => {
    renderWizard();
    const user = await connect();

    await user.type(await screen.findByLabelText("New user"), "  Eve ");
    await user.click(screen.getByRole("button", { name: "Continue" }));

    await waitFor(() => expect(onDone).toHaveBeenCalled());
    expect(mockApi.chooseUser).toHaveBeenCalledWith("Eve");
  });

  it("keeps Continue disabled until a user is picked or a name typed", async () => {
    renderWizard();
    const user = await connect();

    const next = screen.getByRole("button", { name: "Continue" });
    expect(next).toBeDisabled();
    await user.type(screen.getByLabelText("New user"), "   ");
    expect(next).toBeDisabled();
    await user.click(await screen.findByRole("radio", { name: "Kevin" }));
    expect(next).toBeEnabled();
  });

  it("offers only a new user when the server has none", async () => {
    mockApi.listUsers.mockResolvedValue([]);
    renderWizard();
    await connect();

    expect(await screen.findByLabelText("New user")).toBeInTheDocument();
    await waitFor(() => expect(mockApi.listUsers).toHaveBeenCalled());
    expect(screen.queryByRole("radio", { name: "Bob" })).not.toBeInTheDocument();
  });

  it("shows the backend's message when choosing the user fails", async () => {
    mockApi.chooseUser.mockRejectedValue({ code: "failed", message: "PUT users/eve/user.json returned 403" });
    renderWizard();
    const user = await connect();

    await user.type(screen.getByLabelText("New user"), "Eve");
    await user.click(screen.getByRole("button", { name: "Continue" }));

    expect(await screen.findByRole("alert")).toHaveTextContent("PUT users/eve/user.json returned 403");
    expect(onDone).not.toHaveBeenCalled();
  });
});
