/// <reference types="node" />
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

const here = dirname(fileURLToPath(import.meta.url));
const palette = JSON.parse(
  readFileSync(resolve(here, "../../../design/tokens.json"), "utf8"),
).palette;
const indexCss = readFileSync(resolve(here, "index.css"), "utf8");

function cssVar(name: string): string {
  const match = indexCss.match(new RegExp(`--${name}:\\s*([^;]+);`));
  if (!match) throw new Error(`--${name} is not defined in index.css`);
  return match[1].trim().toLowerCase();
}

function normalize(value: string): string {
  return value.replace(/\s+/g, "").toLowerCase();
}

describe("index.css follows design/tokens.json", () => {
  it.each([
    ["primary", palette.primary["500"]],
    ["ring", palette.primary["500"]],
    ["sync", palette.syncOnDark],
    ["warning", palette.warning],
    ["destructive", palette.error],
    ["background", palette.surface?.["0"]],
    ["panel", palette.surface?.["1"]],
    ["field", palette.surface?.["2"]],
    ["raised", palette.surface?.["3"]],
    ["selected", palette.surface?.["4"]],
    ["border", palette.hairline],
    ["soft-foreground", palette.neutral["300"]],
  ])("--%s matches its token", (name, token) => {
    expect(token, `token for --${name} is missing`).toBeTypeOf("string");
    expect(normalize(cssVar(name))).toBe(normalize(token as string));
  });
});
