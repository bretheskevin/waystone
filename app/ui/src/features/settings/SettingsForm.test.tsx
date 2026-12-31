import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { mockApi, resetApi, settings } from "@/test/api-mock";
import { renderWithClient } from "@/test/render";
import { SettingsForm } from "./SettingsForm";

vi.mock("@/lib/api", async () => (await import("@/test/api-mock")).apiModule);

beforeEach(() => {
  resetApi();
});

describe("SettingsForm", () => {
  it("shows the auto sync and start at login switches as the settings hold them", () => {
    renderWithClient(<SettingsForm settings={settings({ autoSync: true, startAtLogin: false })} onSessionCleared={() => {}} />);

    expect(screen.getByRole("switch", { name: "Sync automatically" })).toBeChecked();
    expect(screen.getByRole("switch", { name: "Start at login" })).not.toBeChecked();
  });

  it("sends both switches when the settings are saved", async () => {
    const user = userEvent.setup();
    renderWithClient(<SettingsForm settings={settings({ autoSync: true, startAtLogin: false })} onSessionCleared={() => {}} />);

    await user.click(screen.getByRole("switch", { name: "Sync automatically" }));
    await user.click(screen.getByRole("switch", { name: "Start at login" }));
    await user.click(screen.getByRole("button", { name: "Save changes" }));

    await waitFor(() =>
      expect(mockApi.saveSettings).toHaveBeenCalledWith({
        serverUrl: "https://saves.example.test",
        username: "player",
        webdavPassword: null,
        conflictPolicy: "prompt",
        safetyBackup: true,
        autoSync: false,
        startAtLogin: true,
      }),
    );
  });
});
