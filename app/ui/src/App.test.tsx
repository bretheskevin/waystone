import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { appInfo, detected, mockApi, resetApi } from "@/test/api-mock";
import { renderWithClient } from "@/test/render";
import App from "./App";

vi.mock("@/lib/api", async () => (await import("@/test/api-mock")).apiModule);

beforeEach(() => resetApi());

describe("first run", () => {
  it("switches to unlock with the server URL kept when the server already has a vault", async () => {
    const user = userEvent.setup();
    mockApi.appInfo.mockResolvedValue(appInfo({ configured: false, unlocked: false, serverUrl: "" }));
    mockApi.setup.mockRejectedValue({ code: "vaultExists", message: "This server already has saves." });
    renderWithClient(<App />);

    await user.type(await screen.findByLabelText("Server URL"), "https://dav.example.test/waystone");
    await user.type(screen.getByLabelText("WebDAV username"), "player");
    await user.type(screen.getByLabelText("WebDAV password"), "secret");
    await user.click(screen.getByRole("button", { name: "Continue" }));
    await user.click(await screen.findByRole("button", { name: "Set up" }));

    expect(await screen.findByRole("heading", { name: "Unlock Waystone" })).toBeInTheDocument();
    expect(screen.getByText("dav.example.test/waystone")).toBeInTheDocument();
  });

  it("rejects a mismatched passphrase confirmation without calling setup", async () => {
    const user = userEvent.setup();
    mockApi.appInfo.mockResolvedValue(appInfo({ configured: false, unlocked: false, serverUrl: "" }));
    renderWithClient(<App />);

    await user.type(await screen.findByLabelText("Server URL"), "https://dav.example.test");
    await user.type(screen.getByLabelText("WebDAV username"), "player");
    await user.type(screen.getByLabelText("WebDAV password"), "secret");
    await user.click(screen.getByRole("button", { name: "Continue" }));
    await user.click(await screen.findByRole("switch", { name: "Encrypt saves with a passphrase" }));
    await user.type(screen.getByLabelText("Passphrase"), "correct horse");
    await user.type(screen.getByLabelText("Confirm passphrase"), "correct hose");
    await user.click(screen.getByRole("button", { name: "Set up" }));

    expect(await screen.findByText("The passphrases don't match.")).toBeInTheDocument();
    expect(mockApi.setup).not.toHaveBeenCalled();
  });
});

describe("settings", () => {
  it("routes to unlock when saving clears the session", async () => {
    const user = userEvent.setup();
    mockApi.saveSettings.mockResolvedValue({ effect: "clearSession" });
    renderWithClient(<App />);

    await user.click(await screen.findByRole("button", { name: "Settings" }));
    const url = await screen.findByLabelText("Server URL");
    await user.clear(url);
    await user.type(url, "https://other.example.test");
    await user.click(screen.getByRole("button", { name: "Save changes" }));

    await waitFor(() => expect(mockApi.saveSettings).toHaveBeenCalled());
    expect(await screen.findByRole("heading", { name: "Unlock Waystone" })).toBeInTheDocument();
  });
});

describe("library", () => {
  it("keeps the emulators banner dismissed after visiting another screen", async () => {
    const user = userEvent.setup();
    mockApi.detectSources.mockResolvedValue([detected()]);
    renderWithClient(<App />);

    await user.click(await screen.findByRole("button", { name: "Dismiss" }));
    await user.click(screen.getByRole("button", { name: "Settings" }));
    await screen.findByLabelText("Server URL");
    await user.click(screen.getByRole("button", { name: "Library" }));

    await screen.findByRole("button", { name: /Pokémon Emerald/ });
    expect(screen.queryByText(/found on this PC/)).not.toBeInTheDocument();
  });
});
