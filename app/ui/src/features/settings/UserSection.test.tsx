import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { useSelection } from "@/features/shell/selection";
import { mockApi, resetApi, user as userOf } from "@/test/api-mock";
import { renderWithClient } from "@/test/render";
import { UserSection } from "./UserSection";

vi.mock("@/lib/api", async () => (await import("@/test/api-mock")).apiModule);

beforeEach(() => resetApi());

describe("UserSection", () => {
  it("shows the current user", () => {
    renderWithClient(<UserSection user={userOf("Kevin")} />);

    expect(screen.getByText("Kevin")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Change user" })).toBeInTheDocument();
  });

  it("switches to the picked user and forgets the selected save", async () => {
    const user = userEvent.setup();
    renderWithClient(<UserSection user={userOf("Kevin")} />);
    useSelection.setState({ selected: { targetId: 1, groupKey: "gba/EMERALD/battery" } });

    await user.click(screen.getByRole("button", { name: "Change user" }));
    await user.click(await screen.findByRole("radio", { name: "Bob" }));
    await user.click(screen.getByRole("button", { name: "Continue" }));

    await waitFor(() => expect(mockApi.chooseUser).toHaveBeenCalledWith("Bob"));
    await waitFor(() => expect(useSelection.getState().selected).toBeNull());
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
  });
});
