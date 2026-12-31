import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { appInfo, detected, mockApi, resetApi } from "@/test/api-mock";
import { renderWithClient } from "@/test/render";
import App from "./App";

vi.mock("@/lib/api", async () => (await import("@/test/api-mock")).apiModule);

beforeEach(() => resetApi());

describe("first run", () => {
  it("goes from the setup form straight into the library", async () => {
    const user = userEvent.setup();
    mockApi.appInfo.mockResolvedValue(appInfo({ configured: false, unlocked: false, serverUrl: "" }));
    renderWithClient(<App />);

    await user.type(await screen.findByLabelText("Server URL"), "https://dav.example.test/waystone");
    await user.type(screen.getByLabelText("WebDAV username"), "player");
    await user.type(screen.getByLabelText("WebDAV password"), "secret");
    mockApi.appInfo.mockResolvedValue(appInfo());
    await user.click(screen.getByRole("button", { name: "Connect" }));

    expect(await screen.findByRole("button", { name: /Pokémon Emerald/ })).toBeInTheDocument();
    expect(mockApi.setup).toHaveBeenCalledWith({
      serverUrl: "https://dav.example.test/waystone",
      username: "player",
      webdavPassword: "secret",
    });
  });
});

describe("settings", () => {
  it("routes to sign in when saving clears the session", async () => {
    const user = userEvent.setup();
    mockApi.saveSettings.mockResolvedValue({ effect: "clearSession" });
    renderWithClient(<App />);

    await user.click(await screen.findByRole("button", { name: "Settings" }));
    const url = await screen.findByLabelText("Server URL");
    await user.clear(url);
    await user.type(url, "https://other.example.test");
    await user.click(screen.getByRole("button", { name: "Save changes" }));

    await waitFor(() => expect(mockApi.saveSettings).toHaveBeenCalled());
    expect(await screen.findByRole("heading", { name: "Sign in" })).toBeInTheDocument();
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
