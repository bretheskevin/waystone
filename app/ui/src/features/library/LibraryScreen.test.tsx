import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { catalog, detected, foundLayout, mockApi, resetApi, row, scan, target } from "@/test/api-mock";
import { renderWithClient } from "@/test/render";
import type { TargetScan } from "@/lib/types";
import { LibraryScreen } from "./LibraryScreen";

vi.mock("@/lib/api", async () => (await import("@/test/api-mock")).apiModule);

beforeEach(() => resetApi());

function renderLibrary() {
  return renderWithClient(<LibraryScreen onNavigate={() => {}} />);
}

// Through the keyboard: jsdom has no layout, so a pointer moving into a submenu closes it.
async function chooseSourceAction(user: ReturnType<typeof userEvent.setup>, source: string, action: string) {
  await user.click(await screen.findByRole("button", { name: "Sources" }));
  (await screen.findByRole("menuitem", { name: new RegExp(`^${source}`) })).focus();
  await user.keyboard("{ArrowRight}");
  (await screen.findByRole("menuitem", { name: action })).focus();
  await user.keyboard("{Enter}");
}

describe("LibraryScreen", () => {
  it("offers to push a save that is newer on this PC", async () => {
    const user = userEvent.setup();
    mockApi.scanAll.mockResolvedValue([
      scan([
        row({ groupKey: "a", name: "Golden Sun", status: { kind: "inSync" } }),
        row({ groupKey: "b", name: "Metroid Fusion", status: { kind: "ahead" } }),
      ]),
    ]);
    renderLibrary();

    await user.click(await screen.findByRole("button", { name: /Metroid Fusion/ }));

    expect(screen.getByRole("button", { name: "Push this save" })).toBeInTheDocument();
    expect(screen.getByText("Your save on this PC is newer than the server's.")).toBeInTheDocument();
  });

  it("labels only the tiles whose save needs something", async () => {
    mockApi.scanAll.mockResolvedValue([
      scan([
        row({ groupKey: "a", name: "Golden Sun", status: { kind: "inSync" } }),
        row({ groupKey: "b", name: "Metroid Fusion", status: { kind: "ahead" } }),
      ]),
    ]);
    renderLibrary();

    expect(await screen.findByRole("button", { name: /Metroid Fusion/ })).toHaveTextContent("Push needed");
    expect(screen.getByRole("button", { name: /Golden Sun/ })).not.toHaveTextContent("In sync");
  });

  it("rescans when the window comes back to the front", async () => {
    renderLibrary();
    await screen.findByRole("button", { name: "Sources" });
    expect(mockApi.scanAll).toHaveBeenCalledTimes(1);

    fireEvent.focus(window);

    await waitFor(() => expect(mockApi.scanAll).toHaveBeenCalledTimes(2));
    expect(mockApi.scanConflicts).toHaveBeenCalledTimes(0);
  });

  it("filters tiles by name", async () => {
    const user = userEvent.setup();
    mockApi.scanAll.mockResolvedValue([
      scan([row({ groupKey: "a", name: "Golden Sun" }), row({ groupKey: "b", name: "Metroid Fusion" })]),
    ]);
    renderLibrary();

    await user.type(await screen.findByRole("searchbox", { name: "Search games" }), "metr");

    expect(screen.queryByRole("button", { name: /Golden Sun/ })).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: /Metroid Fusion/ })).toBeInTheDocument();
  });

  it("shows an empty state with add source when there are no sources", async () => {
    mockApi.listTargets.mockResolvedValue([]);
    mockApi.scanAll.mockResolvedValue([]);
    renderLibrary();

    expect(await screen.findByText("Add a folder of saves to start syncing.")).toBeInTheDocument();
  });

  it("shows no source chips or skeleton before the empty state while sources load", async () => {
    let resolveTargets: (t: never[]) => void = () => {};
    mockApi.listTargets.mockReturnValue(new Promise((r) => (resolveTargets = r)));
    mockApi.scanAll.mockResolvedValue([]);
    renderLibrary();

    expect(screen.queryByRole("tablist", { name: "Sources" })).not.toBeInTheDocument();
    expect(document.querySelector("[aria-busy=true]")).toBeNull();
    resolveTargets([]);
    expect(await screen.findByText("Add a folder of saves to start syncing.")).toBeInTheDocument();
    expect(screen.queryByRole("tablist", { name: "Sources" })).not.toBeInTheDocument();
  });

  it("dates the server copy of a save this PC pushed as coming from this PC", async () => {
    mockApi.scanAll.mockResolvedValue([scan([row({ remoteMtime: "2026-12-24T18:02:00Z", remoteDevice: null })])]);
    renderLibrary();

    const panel = await screen.findByRole("complementary", { name: "Selected game" });
    expect(await within(panel).findByText(/from this PC$/)).toBeInTheDocument();
    expect(panel).not.toHaveTextContent("Not on the server yet");
  });

  it("names another device by the first 8 characters of its generated id", async () => {
    mockApi.scanAll.mockResolvedValue([scan([row({ remoteDevice: "34aa6a7c-1f2e-4d5b-9c8a-0123456789ab" })])]);
    renderLibrary();

    const panel = await screen.findByRole("complementary", { name: "Selected game" });
    expect(await within(panel).findByText(/from 34aa6a7c$/)).toBeInTheDocument();
  });

  it("says a save with no head is not on the server yet", async () => {
    mockApi.scanAll.mockResolvedValue([scan([row({ status: { kind: "ahead" }, remoteMtime: null, remoteDevice: null })])]);
    renderLibrary();

    const panel = await screen.findByRole("complementary", { name: "Selected game" });
    expect(await within(panel).findByText("Not on the server yet")).toBeInTheDocument();
  });

  it("does not repeat a source named after its system under the game name", async () => {
    mockApi.listTargets.mockResolvedValue([target({ id: 0, name: "Switch", adapter: "jksv", system: "switch" })]);
    mockApi.scanAll.mockResolvedValue([scan([row({ targetId: 0, groupKey: "0100", name: "Splatoon 3", system: "switch" })])]);
    renderLibrary();

    const panel = await screen.findByRole("complementary", { name: "Selected game" });
    await within(panel).findByRole("heading", { name: "Splatoon 3" });
    expect(within(panel).getByText("Switch", { selector: "span.text-muted-foreground" })).toBeInTheDocument();
    expect(panel).not.toHaveTextContent("Nintendo Switch");
  });

  it("renumbers the later sources' games when a source is removed", async () => {
    const user = userEvent.setup();
    mockApi.listTargets.mockResolvedValue([
      target({ id: 0, name: "JKSV", adapter: "jksv", system: "switch" }),
      target({ id: 1, name: "RetroArch" }),
    ]);
    mockApi.scanAll.mockResolvedValue([
      scan([row({ targetId: 0, groupKey: "0100", name: "Splatoon 3", system: "switch" })]),
      scan([row({ targetId: 1, groupKey: "gba/MF", name: "Metroid Fusion", status: { kind: "ahead" } })]),
    ]);
    mockApi.removeTarget.mockResolvedValue([target({ id: 0, name: "RetroArch" })]);
    renderLibrary();

    await chooseSourceAction(user, "JKSV", "Remove");
    await user.click(await screen.findByRole("button", { name: "Remove source" }));
    await waitFor(() => expect(screen.queryByRole("button", { name: /Splatoon 3/ })).not.toBeInTheDocument());

    await user.click(screen.getByRole("button", { name: /Metroid Fusion/ }));
    await user.click(screen.getByRole("button", { name: "Push this save" }));

    expect(mockApi.startSync).toHaveBeenCalledWith({ kind: "save", id: 0, groupKey: "gba/MF" }, "push");
  });

  it("rescans when a source is removed while the library scan still runs", async () => {
    const user = userEvent.setup();
    mockApi.listTargets.mockResolvedValue([
      target({ id: 0, name: "JKSV", adapter: "jksv", system: "switch" }),
      target({ id: 1, name: "RetroArch" }),
    ]);
    let answerFirstScan: (scans: TargetScan[]) => void = () => {};
    mockApi.scanAll
      .mockReturnValueOnce(new Promise<TargetScan[]>((resolve) => (answerFirstScan = resolve)))
      .mockResolvedValue([
        scan([row({ targetId: 0, groupKey: "gba/MF", name: "Metroid Fusion", status: { kind: "ahead" } })]),
      ]);
    mockApi.removeTarget.mockResolvedValue([target({ id: 0, name: "RetroArch" })]);
    renderLibrary();

    await chooseSourceAction(user, "JKSV", "Remove");
    await user.click(await screen.findByRole("button", { name: "Remove source" }));
    await waitFor(() => expect(mockApi.scanAll).toHaveBeenCalledTimes(2));
    // The first scan answers late, with the ids from before the removal.
    answerFirstScan([
      scan([row({ targetId: 0, groupKey: "0100", name: "Splatoon 3", system: "switch" })]),
      scan([row({ targetId: 1, groupKey: "gba/MF", name: "Metroid Fusion", status: { kind: "ahead" } })]),
    ]);

    await user.click(await screen.findByRole("button", { name: /Metroid Fusion/ }));
    await user.click(screen.getByRole("button", { name: "Push this save" }));

    expect(screen.queryByRole("button", { name: /Splatoon 3/ })).not.toBeInTheDocument();
    expect(mockApi.startSync).toHaveBeenCalledWith({ kind: "save", id: 0, groupKey: "gba/MF" }, "push");
  });

  it("drops a source rescan that answers after another source was removed", async () => {
    const user = userEvent.setup();
    mockApi.listTargets.mockResolvedValue([
      target({ id: 0, name: "JKSV", adapter: "jksv", system: "switch" }),
      target({ id: 1, name: "RetroArch" }),
      target({ id: 2, name: "mGBA" }),
    ]);
    mockApi.scanAll
      .mockResolvedValueOnce([
        scan([], { targetId: 0 }),
        scan([row({ targetId: 1, groupKey: "gba/GS", name: "Golden Sun" })]),
        scan([row({ targetId: 2, groupKey: "gba/MF", name: "Metroid Fusion" })]),
      ])
      .mockResolvedValue([
        scan([row({ targetId: 0, groupKey: "gba/GS", name: "Golden Sun" })]),
        scan([row({ targetId: 1, groupKey: "gba/MF", name: "Metroid Fusion" })]),
      ]);
    let answerRescan: (scan: TargetScan) => void = () => {};
    mockApi.scanTarget.mockReturnValue(new Promise<TargetScan>((resolve) => (answerRescan = resolve)));
    mockApi.removeTarget.mockResolvedValue([target({ id: 0, name: "RetroArch" }), target({ id: 1, name: "mGBA" })]);
    renderLibrary();

    await chooseSourceAction(user, "RetroArch", "Rescan");
    await chooseSourceAction(user, "JKSV", "Remove");
    await user.click(await screen.findByRole("button", { name: "Remove source" }));
    await user.click(screen.getByRole("button", { name: "Sources" }));
    await waitFor(() => expect(screen.queryByRole("menuitem", { name: /^JKSV/ })).not.toBeInTheDocument());
    await user.keyboard("{Escape}");
    // RetroArch's rescan answers late, under the id mGBA holds since the removal.
    answerRescan(scan([row({ targetId: 1, groupKey: "gba/GS", name: "Golden Sun" })]));

    await waitFor(() => expect(mockApi.scanAll).toHaveBeenCalledTimes(2));
    expect(await screen.findByRole("button", { name: /Metroid Fusion/ })).toBeInTheDocument();
    expect(screen.getAllByRole("button", { name: /Golden Sun/ })).toHaveLength(1);
  });

  it("pushes one source from its menu", async () => {
    const user = userEvent.setup();
    renderLibrary();

    await chooseSourceAction(user, "RetroArch", "Push");

    expect(mockApi.startSync).toHaveBeenCalledWith({ kind: "target", id: 1 }, "push");
  });

  it("keeps a ROM folder without an emulator preset presetless when it is edited", async () => {
    const user = userEvent.setup();
    mockApi.listTargets.mockResolvedValue([target({ preset: null, saveDir: null })]);
    renderLibrary();

    await chooseSourceAction(user, "RetroArch", "Edit");
    await user.click(await screen.findByRole("button", { name: "Save source" }));

    await waitFor(() =>
      expect(mockApi.upsertTarget).toHaveBeenCalledWith(1, expect.objectContaining({ preset: null, saveDir: null })),
    );
  });

  it("keeps an edited source's layout until another folder is typed, then reads that folder", async () => {
    const user = userEvent.setup();
    mockApi.listTargets.mockResolvedValue([target({ system: "", preset: null, saveDir: null })]);
    mockApi.sourceCatalog.mockResolvedValue({
      ...catalog,
      adapters: [
        ...catalog.adapters,
        { id: "mgba", label: "mGBA", needsSystem: true, fixedSystem: null, usesPresets: false, systems: ["gba", "gbc", "gb"] },
      ],
    });
    mockApi.detectFolderLayout.mockResolvedValue(foundLayout("mgba", ["gba", "gbc", "gb"]));
    renderLibrary();

    await chooseSourceAction(user, "RetroArch", "Edit");
    const dialog = await screen.findByRole("dialog");
    expect(await within(dialog).findByText("ROM folder, saves next to the ROMs")).toBeInTheDocument();
    expect(mockApi.detectFolderLayout).not.toHaveBeenCalled();

    const folder = within(dialog).getByLabelText("Folder");
    await user.clear(folder);
    await user.type(folder, "/home/player/mgba");
    expect(await within(dialog).findByRole("combobox", { name: "System" })).toHaveTextContent("Game Boy Advance");
    await user.click(within(dialog).getByRole("button", { name: "Save source" }));

    expect(mockApi.detectFolderLayout).toHaveBeenCalledTimes(1);
    await waitFor(() =>
      expect(mockApi.upsertTarget).toHaveBeenCalledWith(
        1,
        expect.objectContaining({ path: "/home/player/mgba", adapter: "mgba", system: "gba" }),
      ),
    );
  });

  it("opens the save folder of the selected game", async () => {
    const user = userEvent.setup();
    renderLibrary();

    const panel = await screen.findByRole("complementary", { name: "Selected game" });
    await user.click(await within(panel).findByRole("button", { name: "Open save folder" }));

    expect(mockApi.openPath).toHaveBeenCalledWith("/saves");
  });

  describe("emulators found on this PC", () => {
    it("announces the emulators not added yet", async () => {
      mockApi.detectSources.mockResolvedValue([
        detected(),
        detected({ emulator: "mgba", emulatorLabel: "mGBA" }),
        detected({ emulator: "melonds", emulatorLabel: "melonDS", alreadyAdded: true }),
      ]);
      renderLibrary();

      expect(await screen.findByText("2 emulators found on this PC")).toBeInTheDocument();
    });

    it("says emulator in the singular for one", async () => {
      mockApi.detectSources.mockResolvedValue([detected()]);
      renderLibrary();

      expect(await screen.findByText("1 emulator found on this PC")).toBeInTheDocument();
    });

    it("stays quiet when every emulator found is already a source", async () => {
      mockApi.detectSources.mockResolvedValue([detected({ alreadyAdded: true })]);
      renderLibrary();

      await screen.findByRole("button", { name: /Pokémon Emerald/ });
      await waitFor(() => expect(mockApi.detectSources).toHaveBeenCalled());
      expect(screen.queryByText(/found on this PC/)).not.toBeInTheDocument();
    });

    it("hides the banner once dismissed", async () => {
      const user = userEvent.setup();
      mockApi.detectSources.mockResolvedValue([detected()]);
      renderLibrary();

      await screen.findByText("1 emulator found on this PC");
      await user.click(screen.getByRole("button", { name: "Dismiss" }));

      expect(screen.queryByText("1 emulator found on this PC")).not.toBeInTheDocument();
      expect(mockApi.upsertTarget).not.toHaveBeenCalled();
    });

    it("adds a reviewed emulator with what was found", async () => {
      const user = userEvent.setup();
      mockApi.detectSources.mockResolvedValue([detected()]);
      renderLibrary();

      await user.click(await screen.findByRole("button", { name: "Review" }));
      const dialog = await screen.findByRole("dialog");
      expect(within(dialog).getByText("Found on this PC")).toBeInTheDocument();
      await user.click(within(dialog).getByRole("button", { name: /RetroArch/ }));

      expect(within(dialog).getByLabelText("Folder")).toHaveValue("/home/player/roms");
      expect(within(dialog).getByText("Found RetroArch: RetroArch's settings (retroarch.cfg)")).toBeInTheDocument();
      await user.click(within(dialog).getByRole("button", { name: "Add source" }));

      await waitFor(() =>
        expect(mockApi.upsertTarget).toHaveBeenCalledWith(null, {
          name: "RetroArch",
          path: "/home/player/roms",
          adapter: "rom_keyed",
          system: "",
          preset: "retroarch",
          saveDir: "/home/player/.config/retroarch/saves",
          profile: null,
        }),
      );
      await waitFor(() => expect(mockApi.detectSources).toHaveBeenCalledTimes(2));
    });

    it("looks again for which emulators are sources once one is removed", async () => {
      const user = userEvent.setup();
      mockApi.listTargets.mockResolvedValue([target({ id: 0, name: "RetroArch" })]);
      mockApi.detectSources.mockResolvedValue([detected({ alreadyAdded: true })]);
      renderLibrary();

      await chooseSourceAction(user, "RetroArch", "Remove");
      mockApi.detectSources.mockResolvedValue([detected()]);
      await user.click(await screen.findByRole("button", { name: "Remove source" }));

      expect(await screen.findByText("1 emulator found on this PC")).toBeInTheDocument();
    });
  });
});
