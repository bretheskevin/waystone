import { describe, expect, it } from "vitest";
import { countOf, deviceName, displayHost, formatBytes, formatTime, shortHash } from "./format";

describe("countOf", () => {
  it("puts the word in the plural for any count but one", () => {
    expect(countOf(1, "save")).toBe("1 save");
    expect(countOf(0, "save")).toBe("0 saves");
    expect(countOf(2, "emulator")).toBe("2 emulators");
  });
});

describe("formatTime", () => {
  it("formats an RFC 3339 time as month, day and 24h local time", () => {
    const local = new Date(2026, 11, 25, 21, 14).toISOString();
    expect(formatTime(local)).toBe("Dec 25, 21:14");
  });

  it("formats the compact UTC times history versions and snapshots are named by", () => {
    expect(formatTime("20261225T211400Z")).toBe(formatTime("2026-12-25T21:14:00Z"));
    expect(formatTime("20261225T211400.123Z")).toBe(formatTime("2026-12-25T21:14:00Z"));
    expect(formatTime("20261225T211400Z")).not.toBe("20261225T211400Z");
  });

  it("returns a non-date string as given", () => {
    expect(formatTime("20261225-211400")).toBe("20261225-211400");
  });

  it("says never for a missing time", () => {
    expect(formatTime(null)).toBe("Never");
  });
});

describe("formatBytes", () => {
  it("formats bytes with one decimal above a kilobyte", () => {
    expect(formatBytes(512)).toBe("512 B");
    expect(formatBytes(1536)).toBe("1.5 KB");
    expect(formatBytes(3 * 1024 * 1024)).toBe("3.0 MB");
  });
});

describe("shortHash", () => {
  it("keeps the first 8 characters", () => {
    expect(shortHash("a1b2c3d4e5f6a7b8")).toBe("a1b2c3d4");
  });
});

describe("deviceName", () => {
  it("shortens a generated UUID device id to its first 8 characters", () => {
    expect(deviceName("34aa6a7c-1f2e-4d5b-9c8a-0123456789ab")).toBe("34aa6a7c");
  });

  it("keeps a named device id as it is", () => {
    expect(deviceName("switch-oled")).toBe("switch-oled");
  });

  it("calls this device's own head, or a head without a device, this PC", () => {
    expect(deviceName(null)).toBe("this PC");
    expect(deviceName("desk-pc", "desk-pc")).toBe("this PC");
  });
});

describe("displayHost", () => {
  it("shows the host and path of a server URL, never its credentials", () => {
    expect(displayHost("https://user:secret@dav.example.test/waystone")).toBe("dav.example.test/waystone");
    expect(displayHost("http://127.0.0.1:5055/")).toBe("127.0.0.1:5055");
  });

  it("returns a value that is not a URL as given", () => {
    expect(displayHost("not a url")).toBe("not a url");
  });
});
