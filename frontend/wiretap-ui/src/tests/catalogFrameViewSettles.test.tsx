// @vitest-environment jsdom
//
// A frame view with a byte layout renders and then settles: its colour map must
// not feed back through BitPreview's `onColorMapping` on every render.

import { createElement } from "react";
import { createRoot } from "react-dom/client";
import { describe, it, expect, vi } from "vitest";
import "../i18n";
import type { BitLayout } from "../types/catalogModel";

const layout: BitLayout = {
  byteLength: 2,
  order: { bank: "registers", endianness: "big", wordOrder: null },
  ranges: [{ name: "PackVoltage", startBit: 0, bitLength: 16, kind: "signal", edited: false, cells: [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15] }],
};

vi.mock("../api/catalog", () => ({ frameLayout: vi.fn(async () => layout) }));
vi.mock("../hooks/useSettings", () => ({ useSettings: () => ({ settings: null }) }));

import FrameSignalsSection from "../apps/catalog/views/FrameSignalsSection";
import { catalogToTree } from "../apps/catalog/tree/catalogToTree";
import { findNodeByPath } from "../apps/catalog/tree/treeUtils";
import type { Catalog } from "../types/catalogModel";
import { fixtureJson } from "./catalogGoldens";

Object.assign(globalThis, {
  IS_REACT_ACT_ENVIRONMENT: false,
  ResizeObserver: class {
    observe() {}
    disconnect() {}
  },
});

describe("a frame view with a byte layout", () => {
  it("settles instead of updating itself on every render", async () => {
    const node = findNodeByPath(catalogToTree(fixtureJson<Catalog>("catalog/uds.catalog.json")), ["frame", "uds", "pack_voltage"])!;
    const errors = vi.spyOn(console, "error").mockImplementation(() => {});
    const noop = () => {};
    createRoot(document.createElement("div")).render(
      createElement(FrameSignalsSection, {
        selectedNode: node,
        editingSignal: false,
        onAddSignal: noop,
        onEditSignal: noop,
        onRequestDeleteSignal: noop,
        onAddMux: noop,
      }),
    );
    // Outside `act`, so a loop shows as React's own warning rather than a hang.
    await new Promise((resolve) => setTimeout(resolve, 300));
    const looped = errors.mock.calls.filter((call) => String(call[0]).includes("Maximum update depth"));
    errors.mockRestore();
    expect(looped).toEqual([]);
  });
});
