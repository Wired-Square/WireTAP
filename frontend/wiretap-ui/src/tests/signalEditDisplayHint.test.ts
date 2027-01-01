import { describe, it, expect, vi } from "vitest";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";

vi.mock("../api/catalog", () => ({ editCatalogOps: vi.fn(async () => "RESULT_TOML") }));

import { editCatalogOps } from "../api/catalog";
import { upsertSignalToml } from "../apps/catalog/editorOps";
import { signalFieldsFor } from "../apps/catalog/hooks/handlers/useSignalHandlers";
import { catalogToTree } from "../apps/catalog/tree/catalogToTree";
import type { TomlNode } from "../apps/catalog/types";
import type { Catalog, Signal } from "../types/catalogModel";

const catalog = JSON.parse(
  readFileSync(resolve(__dirname, "fixtures/display-hints.catalog.json"), "utf-8"),
) as Catalog;

function findNode(nodes: TomlNode[], path: string[]): TomlNode | undefined {
  for (const n of nodes) {
    if (n.path.join("/") === path.join("/")) return n;
    const found = findNode(n.children ?? [], path);
    if (found) return found;
  }
  return undefined;
}

// The Rust half, that `catalog.edit` keeps a `display` it is given, is
// `editing_a_signal_keeps_its_display_hint` in the app crate.
describe("editing a signal", () => {
  it("keeps its display hint", async () => {
    const node = findNode(catalogToTree(catalog), ["frame", "can", "0x100", "mux", "1", "signals", "0"]);
    const fields = { ...signalFieldsFor(node!.metadata!.signal!), unit: "kPa" };

    await upsertSignalToml("", ["frame", "can", "0x100", "mux", "1"], fields, 0);

    expect(vi.mocked(editCatalogOps).mock.calls[0][1]).toMatchObject([
      {
        op: "UpsertSignal",
        ownerPath: ["frame", "can", "0x100", "mux", "1"],
        index: 0,
        signal: {
          name: "Boost",
          unit: "kPa",
          display: { widget: "rotary", start_angle: -90, end_angle: 90 },
        },
      },
    ]);
  });

  it("keeps its word order, whatever the protocol", () => {
    const signal: Signal = { name: "Energy", startBit: 0, bitLength: 32, wordOrder: "little" };

    expect(signalFieldsFor(signal)).toMatchObject({ wordOrder: "little" });
  });

  it("keeps its range and its writable mark", () => {
    const signal: Signal = { name: "Power", startBit: 0, bitLength: 16, min: 50, max: 10000, writable: true };

    expect(signalFieldsFor(signal)).toMatchObject({ min: 50, max: 10000, writable: true });
  });
});
