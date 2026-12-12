import { describe, it, expect } from "vitest";
import { resources } from "../locales";

const US_SPELLINGS = /\b(analyz\w*|colors?|optimiz\w*)\b/i;

function strings(tree: unknown, path: string): [string, string][] {
  if (typeof tree === "string") return [[path, tree]];
  if (tree && typeof tree === "object") return Object.entries(tree).flatMap(([key, value]) => strings(value, `${path}.${key}`));
  return [];
}

const enAu = strings((resources as Record<string, object>)["en-AU"], "en-AU");

describe("en-AU copy", () => {
  it("uses Australian spellings", () => {
    expect(enAu.filter(([, text]) => US_SPELLINGS.test(text))).toEqual([]);
  });

  it("uses the ellipsis character, never three dots", () => {
    expect(enAu.filter(([, text]) => text.includes("..."))).toEqual([]);
  });
});
