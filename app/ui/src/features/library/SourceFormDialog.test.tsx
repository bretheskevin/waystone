import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { catalog, detected, foundLayout, mockApi, resetApi, target } from "@/test/api-mock";
import { renderWithClient } from "@/test/render";
import type { FolderLayout, SourceCatalog } from "@/lib/types";
import { SourceFormDialog } from "./SourceFormDialog";

vi.mock("@/lib/api", async () => (await import("@/test/api-mock")).apiModule);

beforeEach(() => resetApi());

const melonCatalog: SourceCatalog = {
  ...catalog,
  presets: [...catalog.presets, { id: "melonds", label: "melonDS", needsSaveDir: false }],
};

const melonDS = detected(
  { emulator: "melonds", emulatorLabel: "melonDS", origin: "default", originLabel: "Default location", configPath: null },
  { name: "melonDS", path: "/home/player/roms/nds", preset: "melonds", saveDir: null },
);

// Browses `folder`; `layout`: what reading it returns (unset: the mock as it stands).
async function browseTo(dialog: HTMLElement, folder: string, layout?: FolderLayout) {
  mockApi.pickFolder.mockResolvedValue(folder);
  if (layout) mockApi.detectFolderLayout.mockResolvedValue(layout);
  await userEvent.setup().click((await within(dialog).findAllByRole("button", { name: "Browse" }))[0]);
}

function renderAdd() {
  renderWithClient(<SourceFormDialog open target={null} onOpenChange={() => {}} />);
  return screen.findByRole("dialog");
}

describe("SourceFormDialog", () => {
  it("lists what was found with its save count", async () => {
    mockApi.detectSources.mockResolvedValue([
      detected({ saveCount: 1 }),
      detected({ emulator: "mgba", emulatorLabel: "mGBA", saveCount: null }, { name: "mGBA", path: "" }),
      detected({ emulator: "lichii", emulatorLabel: "Lichii", alreadyAdded: true }),
      detected({ emulator: "melonds", emulatorLabel: "melonDS", saveCount: null }, { name: "melonDS", path: "/nds" }),
    ]);
    const dialog = await renderAdd();

    expect(await within(dialog).findByRole("button", { name: /RetroArch.*1 save$/ })).toBeInTheDocument();
    expect(within(dialog).getByRole("button", { name: /mGBA.*Choose a ROM folder/ })).toBeInTheDocument();
    expect(within(dialog).getByRole("button", { name: /melonDS.*Saves not counted/ })).toBeInTheDocument();
    expect(within(dialog).queryByRole("button", { name: /Lichii/ })).not.toBeInTheDocument();
  });

  it("detects again on demand", async () => {
    const user = userEvent.setup();
    mockApi.detectSources.mockResolvedValue([detected()]);
    const dialog = await renderAdd();

    await user.click(await within(dialog).findByRole("button", { name: "Detect again" }));

    await waitFor(() => expect(mockApi.detectSources).toHaveBeenCalledTimes(2));
  });

  it("says when looking for emulators failed and still offers the form", async () => {
    mockApi.detectSources.mockRejectedValue({ code: "failed", message: "emulator detection: task panicked" });
    const dialog = await renderAdd();

    expect(
      await within(dialog).findByText("Looking for emulators failed. emulator detection: task panicked"),
    ).toBeInTheDocument();
    expect(within(dialog).queryByText(/No other emulator found/)).not.toBeInTheDocument();
    expect(within(dialog).getByRole("button", { name: "Add source" })).toBeInTheDocument();
  });

  it("says when a picked emulator app is synced by a source already", async () => {
    const user = userEvent.setup();
    mockApi.pickEmulatorApp.mockResolvedValue("/opt/retroarch");
    mockApi.detectFromExecutable.mockResolvedValue(detected({ alreadyAdded: true }));
    const dialog = await renderAdd();

    await user.click(await within(dialog).findByRole("button", { name: "Choose emulator app…" }));

    expect(await within(dialog).findByText("One of your sources already syncs these saves.")).toBeInTheDocument();
  });

  it("offers the other ROM folders found", async () => {
    const user = userEvent.setup();
    mockApi.detectSources.mockResolvedValue([detected({ romFolders: ["/home/player/roms", "/media/games/gba"] })]);
    const dialog = await renderAdd();

    await user.click(await within(dialog).findByRole("button", { name: /RetroArch/ }));
    await user.click(within(dialog).getByRole("button", { name: "/media/games/gba" }));

    expect(within(dialog).getByLabelText("Folder")).toHaveValue("/media/games/gba");
    expect(within(dialog).getByRole("button", { name: "/media/games/gba" })).toHaveAttribute("aria-pressed", "true");
    expect(within(dialog).getByLabelText("Emulator save folder")).toHaveValue("/home/player/.config/retroarch/saves");
  });

  it("moves a save folder that is the ROM folder along with it", async () => {
    const user = userEvent.setup();
    mockApi.detectSources.mockResolvedValue([
      detected({ romFolders: ["/home/player/roms", "/media/games/gba"] }, { saveDir: "/home/player/roms" }),
    ]);
    const dialog = await renderAdd();

    await user.click(await within(dialog).findByRole("button", { name: /RetroArch/ }));
    await user.click(within(dialog).getByRole("button", { name: "/media/games/gba" }));
    await user.click(within(dialog).getByRole("button", { name: "Add source" }));

    await waitFor(() =>
      expect(mockApi.upsertTarget).toHaveBeenCalledWith(
        null,
        expect.objectContaining({ path: "/media/games/gba", saveDir: "/media/games/gba" }),
      ),
    );
  });

  it("recognizes a picked emulator app and fills the form", async () => {
    const user = userEvent.setup();
    mockApi.sourceCatalog.mockResolvedValue(melonCatalog);
    mockApi.pickEmulatorApp.mockResolvedValue("/opt/melonDS/melonDS");
    mockApi.detectFromExecutable.mockResolvedValue(melonDS);
    const dialog = await renderAdd();

    await user.click(await within(dialog).findByRole("button", { name: "Choose emulator app…" }));

    expect(mockApi.detectFromExecutable).toHaveBeenCalledWith("/opt/melonDS/melonDS");
    expect(await within(dialog).findByText("Found melonDS: Default location")).toBeInTheDocument();
    expect(within(dialog).getByLabelText("Name")).toHaveValue("melonDS");
    expect(within(dialog).getByLabelText("Folder")).toHaveValue("/home/player/roms/nds");
  });

  it("says when the picked app is not an emulator Waystone knows", async () => {
    const user = userEvent.setup();
    const message = "notepad.exe is not an emulator Waystone knows. Supported: RetroArch, mGBA, melonDS, Lichii.";
    mockApi.pickEmulatorApp.mockResolvedValue("C:\\Windows\\notepad.exe");
    mockApi.detectFromExecutable.mockRejectedValue({ code: "invalid", message });
    const dialog = await renderAdd();

    await user.click(await within(dialog).findByRole("button", { name: "Choose emulator app…" }));

    expect(await within(dialog).findByRole("alert")).toHaveTextContent(message);
  });

  it("clears a rejected app's error once a found emulator is picked", async () => {
    const user = userEvent.setup();
    mockApi.detectSources.mockResolvedValue([detected()]);
    mockApi.pickEmulatorApp.mockResolvedValue("C:\\Windows\\notepad.exe");
    mockApi.detectFromExecutable.mockRejectedValue({ code: "invalid", message: "notepad.exe is not an emulator." });
    const dialog = await renderAdd();

    await user.click(await within(dialog).findByRole("button", { name: "Choose emulator app…" }));
    await within(dialog).findByRole("alert");
    await user.click(within(dialog).getByRole("button", { name: /RetroArch/ }));

    expect(within(dialog).queryByRole("alert")).not.toBeInTheDocument();
    expect(within(dialog).getByLabelText("Folder")).toHaveValue("/home/player/roms");
  });

  it("keeps an optional save folder empty for melonDS", async () => {
    const user = userEvent.setup();
    mockApi.sourceCatalog.mockResolvedValue(melonCatalog);
    mockApi.detectSources.mockResolvedValue([melonDS]);
    const dialog = await renderAdd();

    await user.click(await within(dialog).findByRole("button", { name: /melonDS/ }));
    expect(
      within(dialog).getByLabelText("Emulator save folder (optional, empty = next to the ROMs)"),
    ).toHaveValue("");
    await user.click(within(dialog).getByRole("button", { name: "Add source" }));

    await waitFor(() =>
      expect(mockApi.upsertTarget).toHaveBeenCalledWith(null, expect.objectContaining({ preset: "melonds", saveDir: null })),
    );
  });

  it("sends an optional save folder that was filled in", async () => {
    const user = userEvent.setup();
    mockApi.sourceCatalog.mockResolvedValue(melonCatalog);
    mockApi.detectSources.mockResolvedValue([melonDS]);
    const dialog = await renderAdd();

    await user.click(await within(dialog).findByRole("button", { name: /melonDS/ }));
    await user.type(
      within(dialog).getByLabelText("Emulator save folder (optional, empty = next to the ROMs)"),
      "/home/player/melon-saves",
    );
    await user.click(within(dialog).getByRole("button", { name: "Add source" }));

    await waitFor(() =>
      expect(mockApi.upsertTarget).toHaveBeenCalledWith(
        null,
        expect.objectContaining({ preset: "melonds", saveDir: "/home/player/melon-saves" }),
      ),
    );
  });

  describe("folder layout", () => {
    it("has no save layout to pick", async () => {
      const dialog = await renderAdd();

      await within(dialog).findByLabelText("Folder");
      expect(within(dialog).queryByRole("combobox", { name: "Save layout" })).not.toBeInTheDocument();
    });

    it("says what a browsed folder holds and adds it with that layout", async () => {
      const user = userEvent.setup();
      const dialog = await renderAdd();
      await user.type(await within(dialog).findByLabelText("Name"), "Switch");

      await browseTo(dialog, "/media/sd/JKSV", foundLayout("jksv", ["switch"]));

      expect(await within(dialog).findByText("JKSV saves for Switch")).toBeInTheDocument();
      expect(mockApi.detectFolderLayout).toHaveBeenCalledWith("/media/sd/JKSV");
      expect(within(dialog).queryByRole("combobox", { name: "System" })).not.toBeInTheDocument();
      await user.click(within(dialog).getByRole("button", { name: "Add source" }));

      await waitFor(() =>
        expect(mockApi.upsertTarget).toHaveBeenCalledWith(
          null,
          expect.objectContaining({ path: "/media/sd/JKSV", adapter: "jksv", system: "switch" }),
        ),
      );
    });

    it("narrows the system to those the folder can hold, best guess first", async () => {
      const user = userEvent.setup();
      const dialog = await renderAdd();

      await browseTo(dialog, "/home/player/mgba", foundLayout("mgba", ["gba", "gbc", "gb"]));

      const system = await within(dialog).findByRole("combobox", { name: "System" });
      expect(system).toHaveTextContent("Game Boy Advance");
      expect(within(dialog).getByText("mGBA saves")).toBeInTheDocument();
      await user.click(system);
      const options = await screen.findAllByRole("option");
      expect(options.map((o) => o.textContent)).toEqual(["Game Boy Advance", "Game Boy Color", "Game Boy"]);
    });

    it("holds the submit while the folder is being read", async () => {
      const dialog = await renderAdd();
      mockApi.detectFolderLayout.mockReturnValue(new Promise<FolderLayout>(() => {}));

      await browseTo(dialog, "/media/sd/JKSV");

      expect(await within(dialog).findByText("Looking at this folder…")).toBeInTheDocument();
      expect(within(dialog).getByRole("button", { name: "Add source" })).toBeDisabled();
    });

    it("refuses an empty folder", async () => {
      const dialog = await renderAdd();

      await browseTo(dialog, "/media/sd", { kind: "empty" });

      expect(
        await within(dialog).findByText("No saves or ROMs found in this folder. Choose the folder that holds them."),
      ).toBeInTheDocument();
      expect(within(dialog).getByRole("button", { name: "Add source" })).toBeDisabled();
    });

    it("refuses a folder that can't be opened", async () => {
      const dialog = await renderAdd();

      await browseTo(dialog, "/root/saves", { kind: "unreadable", error: "Permission denied" });

      expect(await within(dialog).findByText("Waystone can't open this folder: Permission denied")).toBeInTheDocument();
      expect(within(dialog).getByRole("button", { name: "Add source" })).toBeDisabled();
    });

    it("refuses a folder that doesn't exist", async () => {
      const dialog = await renderAdd();

      await browseTo(dialog, "/gone", { kind: "missing" });

      expect(await within(dialog).findByText("Waystone can't find this folder.")).toBeInTheDocument();
      expect(within(dialog).getByRole("button", { name: "Add source" })).toBeDisabled();
    });

    it("says when checking the folder failed", async () => {
      const dialog = await renderAdd();
      mockApi.detectFolderLayout.mockRejectedValue({ code: "failed", message: "task panicked" });

      await browseTo(dialog, "/roms");

      expect(await within(dialog).findByText("Checking this folder failed. task panicked")).toBeInTheDocument();
      expect(within(dialog).getByRole("button", { name: "Add source" })).toBeDisabled();
    });

    it("picks no emulator for a ROM folder whose saves sit beside the ROMs, unless the user chose one", async () => {
      const user = userEvent.setup();
      mockApi.detectSources.mockResolvedValue([detected()]);
      const dialog = await renderAdd();
      await user.click(await within(dialog).findByRole("button", { name: /RetroArch/ }));
      const emulator = () => within(dialog).getByRole("combobox", { name: "Emulator" });
      expect(emulator()).toHaveTextContent("RetroArch");

      await browseTo(dialog, "/home/player/roms", foundLayout("rom_keyed", [], true));

      expect(await within(dialog).findByText("ROM folder, saves next to the ROMs")).toBeInTheDocument();
      expect(emulator()).toHaveTextContent("None, saves next to the ROMs");

      await user.click(emulator());
      await user.click(await screen.findByRole("option", { name: "RetroArch" }));
      await browseTo(dialog, "/home/player/roms");

      await waitFor(() => expect(mockApi.detectFolderLayout).toHaveBeenCalledTimes(2));
      expect(await within(dialog).findByText("ROM folder, saves next to the ROMs")).toBeInTheDocument();
      expect(emulator()).toHaveTextContent("RetroArch");
    });

    it("reads a folder browsed again, whose contents may have changed", async () => {
      const dialog = await renderAdd();
      await browseTo(dialog, "/media/sd/JKSV", { kind: "empty" });
      expect(
        await within(dialog).findByText("No saves or ROMs found in this folder. Choose the folder that holds them."),
      ).toBeInTheDocument();

      await browseTo(dialog, "/media/sd/JKSV", foundLayout("jksv", ["switch"]));

      expect(await within(dialog).findByText("JKSV saves for Switch")).toBeInTheDocument();
      expect(within(dialog).getByRole("button", { name: "Add source" })).toBeEnabled();
      expect(mockApi.detectFolderLayout).toHaveBeenCalledTimes(2);
    });

    it("looks at a typed folder once typing stops, not at each key", async () => {
      const user = userEvent.setup();
      mockApi.detectFolderLayout.mockResolvedValue(foundLayout("jksv", ["switch"]));
      const dialog = await renderAdd();

      await user.type(await within(dialog).findByLabelText("Folder"), "/sd/JKSV");

      expect(await within(dialog).findByText("JKSV saves for Switch")).toBeInTheDocument();
      expect(mockApi.detectFolderLayout).toHaveBeenCalledTimes(1);
      expect(mockApi.detectFolderLayout).toHaveBeenCalledWith("/sd/JKSV");
    });

    it("says nothing about a cleared folder and holds the submit", async () => {
      const user = userEvent.setup();
      mockApi.detectFolderLayout.mockResolvedValue(foundLayout("jksv", ["switch"]));
      const dialog = await renderAdd();
      const folder = await within(dialog).findByLabelText("Folder");
      await user.type(folder, "/sd/JKSV");
      expect(await within(dialog).findByText("JKSV saves for Switch")).toBeInTheDocument();

      await user.clear(folder);

      expect(within(dialog).queryByText("JKSV saves for Switch")).not.toBeInTheDocument();
      expect(within(dialog).queryByText("Looking at this folder…")).not.toBeInTheDocument();
      expect(within(dialog).getByRole("button", { name: "Add source" })).toBeDisabled();
    });

    it("keeps an emulator proposal's layout, even on another of its ROM folders", async () => {
      const user = userEvent.setup();
      mockApi.detectSources.mockResolvedValue([detected({ romFolders: ["/home/player/roms", "/media/games/gba"] })]);
      const dialog = await renderAdd();

      await user.click(await within(dialog).findByRole("button", { name: /RetroArch/ }));
      expect(within(dialog).getByText("ROM folder")).toBeInTheDocument();
      await user.click(within(dialog).getByRole("button", { name: "/media/games/gba" }));
      await user.click(within(dialog).getByRole("button", { name: "Add source" }));

      await waitFor(() =>
        expect(mockApi.upsertTarget).toHaveBeenCalledWith(
          null,
          expect.objectContaining({ adapter: "rom_keyed", preset: "retroarch", path: "/media/games/gba" }),
        ),
      );
      expect(mockApi.detectFolderLayout).not.toHaveBeenCalled();
    });
  });

  it("offers no detection when a source is edited", async () => {
    mockApi.detectSources.mockResolvedValue([detected()]);
    renderWithClient(<SourceFormDialog open target={target()} onOpenChange={() => {}} />);
    const dialog = await screen.findByRole("dialog");

    await within(dialog).findByRole("button", { name: "Save source" });
    expect(within(dialog).queryByText("Found on this PC")).not.toBeInTheDocument();
    expect(within(dialog).queryByRole("button", { name: "Choose emulator app…" })).not.toBeInTheDocument();
  });

  describe("Lichii profile", () => {
    const lichiiCatalog: SourceCatalog = {
      ...catalog,
      adapters: [
        ...catalog.adapters,
        { id: "lichii", label: "Lichii", needsSystem: false, fixedSystem: "switch", usesPresets: false, systems: ["switch"] },
      ],
    };
    const lichii = (profile: string | null = null) =>
      target({ id: 2, name: "Lichii", path: "/lichii", adapter: "lichii", system: "switch", preset: null, saveDir: null, profile });
    const KEVIN = { id: "11".repeat(16), name: "Kevin" };
    const GUEST = { id: "42".repeat(16), name: "Guest" };

    async function renderEdit(profile: string | null = null) {
      mockApi.sourceCatalog.mockResolvedValue(lichiiCatalog);
      renderWithClient(<SourceFormDialog open target={lichii(profile)} onOpenChange={() => {}} />);
      return screen.findByRole("dialog");
    }

    it("offers the profiles when the folder holds several, the first by default", async () => {
      const user = userEvent.setup();
      mockApi.lichiiProfiles.mockResolvedValue([KEVIN, GUEST]);
      const dialog = await renderEdit();

      const select = await within(dialog).findByRole("combobox", { name: "Profile" });
      expect(select).toHaveTextContent("Kevin");
      expect(mockApi.lichiiProfiles).toHaveBeenCalledWith("/lichii");
      await user.click(select);
      await user.click(await screen.findByRole("option", { name: "Guest" }));
      await user.click(within(dialog).getByRole("button", { name: "Save source" }));

      await waitFor(() =>
        expect(mockApi.upsertTarget).toHaveBeenCalledWith(2, expect.objectContaining({ adapter: "lichii", profile: GUEST.id })),
      );
    });

    it("keeps the stored profile selected", async () => {
      mockApi.lichiiProfiles.mockResolvedValue([KEVIN, GUEST]);
      const dialog = await renderEdit(GUEST.id);

      expect(await within(dialog).findByRole("combobox", { name: "Profile" })).toHaveTextContent("Guest");
    });

    it("keeps Save disabled while the folder's profiles are read", async () => {
      let answer: (profiles: (typeof KEVIN)[]) => void = () => {};
      mockApi.lichiiProfiles.mockReturnValue(new Promise((resolve) => (answer = resolve)));
      const dialog = await renderEdit(GUEST.id);

      await waitFor(() => expect(mockApi.lichiiProfiles).toHaveBeenCalled());
      expect(within(dialog).getByRole("button", { name: "Save source" })).toBeDisabled();
      answer([KEVIN, GUEST]);
      await waitFor(() => expect(within(dialog).getByRole("button", { name: "Save source" })).toBeEnabled());
    });

    it("shows no profile select for a single profile", async () => {
      const user = userEvent.setup();
      mockApi.lichiiProfiles.mockResolvedValue([KEVIN]);
      const dialog = await renderEdit();

      await waitFor(() => expect(mockApi.lichiiProfiles).toHaveBeenCalled());
      const save = within(dialog).getByRole("button", { name: "Save source" });
      await waitFor(() => expect(save).toBeEnabled());
      expect(within(dialog).queryByRole("combobox", { name: "Profile" })).not.toBeInTheDocument();
      await user.click(save);
      await waitFor(() =>
        expect(mockApi.upsertTarget).toHaveBeenCalledWith(2, expect.objectContaining({ profile: null })),
      );
    });

    it("never asks for profiles of another adapter", async () => {
      renderWithClient(<SourceFormDialog open target={target()} onOpenChange={() => {}} />);
      const dialog = await screen.findByRole("dialog");

      await within(dialog).findByRole("button", { name: "Save source" });
      expect(mockApi.lichiiProfiles).not.toHaveBeenCalled();
      expect(within(dialog).queryByRole("combobox", { name: "Profile" })).not.toBeInTheDocument();
    });
  });
});
