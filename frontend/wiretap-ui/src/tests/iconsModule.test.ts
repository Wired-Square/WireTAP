import { describe, it, expect } from "vitest";

const SOURCES = import.meta.glob(["../**/*.{ts,tsx}", "!../generated/**"], {
  query: "?raw",
  import: "default",
  eager: true,
}) as Record<string, string>;

describe("the icons module", () => {
  it("is the only file that imports lucide-react", () => {
    const importers = Object.entries(SOURCES)
      .filter(([, text]) => /["']lucide-react[/"']/.test(text))
      .map(([file]) => file);
    expect(importers).toEqual(["../components/icons.tsx"]);
  });
});
