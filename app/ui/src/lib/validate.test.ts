import { describe, expect, it } from "vitest";
import { validateServerUrl } from "./validate";

describe("validateServerUrl", () => {
  it("accepts http and https addresses", () => {
    expect(validateServerUrl("https://dav.example.test")).toBeNull();
    expect(validateServerUrl(" http://10.0.0.2/dav ")).toBeNull();
  });

  it("rejects an empty address or another scheme", () => {
    expect(validateServerUrl("")).toBe("Enter the address of your WebDAV server.");
    expect(validateServerUrl("ftp://x")).toBe("The address must start with http:// or https://.");
  });
});
