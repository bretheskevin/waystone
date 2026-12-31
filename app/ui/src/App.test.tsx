import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { useSelection } from "@/features/shell/selection";
import { appInfo, detected, mockApi, resetApi, row, scan } from "@/test/api-mock";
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
    mockApi.appInfo.mockResolvedValue(appInfo({ user: null }));
    await user.click(screen.getByRole("button", { name: "Connect" }));
    await user.click(await screen.findByRole("radio", { name: "Kevin" }));
    mockApi.appInfo.mockResolvedValue(appInfo());
    await user.click(screen.getByRole("button", { name: "Continue" }));

    expect(await screen.findByRole("button", { name: /Pokémon Emerald/ })).toBeInTheDocument();
    expect(mockApi.setup).toHaveBeenCalledWith({
      serverUrl: "https://dav.example.test/waystone",
      username: "player",
      webdavPassword: "secret",
    });
  });
});

describe("user", () => {
  it("asks a signed-in session without a user who is playing before the library", async () => {
    const user = userEvent.setup();
    mockApi.appInfo.mockResolvedValue(appInfo({ user: null }));
    renderWithClient(<App />);

    expect(await screen.findByRole("heading", { name: "Who's playing?" })).toBeInTheDocument();
    expect(mockApi.scanAll).not.toHaveBeenCalled();
    await user.type(screen.getByLabelText("New user"), "Eve");
    mockApi.appInfo.mockResolvedValue(appInfo({ user: { slug: "eve", name: "Eve" } }));
    await user.click(screen.getByRole("button", { name: "Continue" }));

    expect(await screen.findByRole("button", { name: /Pokémon Emerald/ })).toBeInTheDocument();
    expect(mockApi.chooseUser).toHaveBeenCalledWith("Eve");
  });

  it("forgets the selected save of the previous space when the user step picks a user", async () => {
    const user = userEvent.setup();
    mockApi.appInfo.mockResolvedValue(appInfo({ user: null }));
    renderWithClient(<App />);
    await user.click(await screen.findByRole("radio", { name: "Bob" }));
    useSelection.setState({ selected: { targetId: 0, groupKey: "gba/EMERALD/battery" } });

    mockApi.appInfo.mockResolvedValue(appInfo({ user: { slug: "bob", name: "Bob" } }));
    await user.click(screen.getByRole("button", { name: "Continue" }));

    await waitFor(() => expect(mockApi.chooseUser).toHaveBeenCalledWith("Bob"));
    expect(useSelection.getState().selected).toBeNull();
  });

  it("changes the user from the settings and shows the new user's library", async () => {
    const user = userEvent.setup();
    renderWithClient(<App />);
    await screen.findByRole("button", { name: /Pokémon Emerald/ });

    await user.click(screen.getByRole("button", { name: "Settings" }));
    await user.click(await screen.findByRole("button", { name: "Change user" }));
    await user.click(await screen.findByRole("radio", { name: "Bob" }));
    mockApi.scanAll.mockResolvedValue([scan([row({ name: "Kirby Squeak Squad", groupKey: "nds/KIRBY/battery" })])]);
    mockApi.appInfo.mockResolvedValue(appInfo({ user: { slug: "bob", name: "Bob" } }));
    await user.click(screen.getByRole("button", { name: "Continue" }));
    await waitFor(() => expect(mockApi.chooseUser).toHaveBeenCalledWith("Bob"));
    await user.click(screen.getByRole("button", { name: "Library" }));

    expect(await screen.findByRole("button", { name: /Kirby Squeak Squad/ })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /Pokémon Emerald/ })).not.toBeInTheDocument();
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
