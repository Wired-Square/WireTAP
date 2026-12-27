// @vitest-environment jsdom

import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, describe, it, expect, vi } from "vitest";
import "../i18n";

vi.mock("../api/catalog", () => ({ frameLayout: vi.fn(async () => null) }));

import SignalView from "../apps/catalog/views/SignalView";
import { catalogToTree } from "../apps/catalog/tree/catalogToTree";
import { findNodeByPath } from "../apps/catalog/tree/treeUtils";
import type { Catalog } from "../types/catalogModel";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const noop = () => {};

describe("a signal's notes in the Catalogue Editor", () => {
  let root: Root;
  afterEach(() => act(() => root.unmount()));

  async function render(notes?: string[]) {
    const signal = { name: "Level", startBit: 0, bitLength: 8, notes };
    const frame = { key: "0x103", frameId: 0x103, protocol: "can", length: 8, signals: [signal] };
    const tree = catalogToTree({ meta: { name: "c", version: 1 }, frames: [frame] } as unknown as Catalog);
    const selectedNode = findNodeByPath(tree, ["frame", "can", "0x103", "signals", "0"])!;
    const host = document.createElement("div");
    root = createRoot(host);
    await act(async () => root.render(<SignalView selectedNode={selectedNode} onEditSignal={noop} onRequestDeleteSignal={noop} />));
    return host.textContent!;
  }

  it("read as lines of text, not JSON", async () => {
    const text = await render(["Rises on charge", 'Marked "SoC" on the label']);
    expect(text).toContain('NotesRises on charge\nMarked "SoC" on the label');
    expect(text).not.toContain("[");
  });

  it("take no space when there are none", async () => {
    expect(await render()).not.toMatch(/notes/i);
  });
});
