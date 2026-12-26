import { screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { mockApi, resetApi, row, scan } from "@/test/api-mock";
import { renderWithClient } from "@/test/render";
import { LibraryScreen } from "./LibraryScreen";

vi.mock("@/lib/api", async () => (await import("@/test/api-mock")).apiModule);

beforeEach(() => resetApi());

function renderLibrary() {
  return renderWithClient(<LibraryScreen onNavigate={() => {}} />);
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
});
