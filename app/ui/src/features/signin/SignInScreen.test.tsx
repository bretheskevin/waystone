import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { mockApi, resetApi } from "@/test/api-mock";
import { renderWithClient } from "@/test/render";
import { SignInScreen } from "./SignInScreen";

vi.mock("@/lib/api", async () => (await import("@/test/api-mock")).apiModule);

beforeEach(() => resetApi());

describe("SignInScreen", () => {
  it("accepts an empty WebDAV password, as setup does", async () => {
    const user = userEvent.setup();
    const onSignedIn = vi.fn();
    mockApi.signInInfo.mockResolvedValue({ needsWebdavPassword: true, offline: null });
    renderWithClient(<SignInScreen serverUrl="http://nas.local/dav" offline={null} onSignedIn={onSignedIn} />);

    await screen.findByLabelText("WebDAV password");
    await user.click(screen.getByRole("button", { name: "Sign in" }));

    await waitFor(() => expect(onSignedIn).toHaveBeenCalled());
    expect(mockApi.signIn).toHaveBeenCalledWith({ webdavPassword: "" });
  });

  it("asks for the WebDAV password only, never a passphrase or a recovery key", async () => {
    mockApi.signInInfo.mockResolvedValue({ needsWebdavPassword: true, offline: null });
    renderWithClient(<SignInScreen serverUrl="http://nas.local/dav" offline={null} onSignedIn={vi.fn()} />);

    expect(await screen.findByRole("heading", { name: "Sign in" })).toBeInTheDocument();
    await screen.findByLabelText("WebDAV password");
    expect(screen.queryByLabelText(/passphrase/i)).not.toBeInTheDocument();
    expect(screen.queryByLabelText(/recovery/i)).not.toBeInTheDocument();
    expect(screen.queryByText(/recovery key/i)).not.toBeInTheDocument();
  });

  it("signs in without a password when the backend knows it", async () => {
    const user = userEvent.setup();
    mockApi.signInInfo.mockResolvedValue({ needsWebdavPassword: false, offline: null });
    renderWithClient(<SignInScreen serverUrl="http://nas.local/dav" offline={null} onSignedIn={vi.fn()} />);

    await waitFor(() => expect(mockApi.signInInfo).toHaveBeenCalled());
    expect(screen.queryByLabelText("WebDAV password")).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Sign in" }));

    await waitFor(() => expect(mockApi.signIn).toHaveBeenCalledWith({ webdavPassword: null }));
  });

  it("keeps the offline banner", async () => {
    mockApi.signInInfo.mockResolvedValue({
      needsWebdavPassword: false,
      offline: { headline: "Can't reach your Waystone server.", detail: "Check it is running." },
    });
    renderWithClient(<SignInScreen serverUrl="http://nas.local/dav" offline={null} onSignedIn={vi.fn()} />);

    expect(await screen.findByRole("alert")).toHaveTextContent("Can't reach your Waystone server.");
  });

  it("shows the server without the credentials its URL may carry", async () => {
    mockApi.signInInfo.mockResolvedValue({ needsWebdavPassword: false, offline: null });
    renderWithClient(
      <SignInScreen serverUrl="https://bob:hunter2@dav.example.test/waystone" offline={null} onSignedIn={vi.fn()} />,
    );

    expect(await screen.findByText("dav.example.test/waystone")).toBeInTheDocument();
    expect(screen.queryByText(/hunter2/)).not.toBeInTheDocument();
  });
});
