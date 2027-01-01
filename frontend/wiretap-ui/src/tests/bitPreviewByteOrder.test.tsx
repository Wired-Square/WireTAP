// @vitest-environment jsdom

import { act, useState, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, describe, it, expect, vi } from "vitest";
import "../i18n";

const api = vi.hoisted(() => ({
  frameLayout: vi.fn(),
  fieldCells: vi.fn(),
  fieldFromDrag: vi.fn(),
}));
vi.mock("../api/catalog", () => api);
vi.mock("../hooks/useSettings", () => ({ useSettings: () => ({ settings: null }) }));

import BitPreview from "../components/BitPreview";
import SignalEditDialog from "../apps/catalog/dialogs/SignalEditDialog";
import SignalView from "../apps/catalog/views/SignalView";
import { catalogToTree } from "../apps/catalog/tree/catalogToTree";
import { findNodeByPath } from "../apps/catalog/tree/treeUtils";
import type { BitLayout, Catalog } from "../types/catalogModel";
import type { SignalFields } from "../types/catalogEdit";

Object.assign(globalThis, {
  IS_REACT_ACT_ENVIRONMENT: true,
  ResizeObserver: class {
    observe() {}
    disconnect() {}
  },
});

const noop = () => {};
const order = { bank: "registers", endianness: "big", wordOrder: null } as const;
const layoutOf = (...ranges: BitLayout["ranges"]): BitLayout => ({ byteLength: 1, order, ranges });

let root: Root;
let host: HTMLElement;
afterEach(() => {
  act(() => root.unmount());
  host.remove();
  vi.clearAllMocks();
});

async function render(node: ReactNode) {
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
  await act(async () => root.render(node));
}

const cellsWith = (className: string) =>
  [...document.querySelectorAll(`[title].${className}`)].map((cell) => Number(cell.textContent)).sort((a, b) => a - b);

describe("the bit preview of a big-endian signal", () => {
  it("lights the cells the decoder reads", async () => {
    api.frameLayout.mockResolvedValue(
      layoutOf({ name: "Nibble", startBit: 0, bitLength: 4, kind: "signal", edited: true, cells: [4, 5, 6, 7] }),
    );
    const frame = { key: "0x100", frameId: 0x100, protocol: "can", length: 1, signals: [{ name: "Nibble", startBit: 0, bitLength: 4 }] };
    const tree = catalogToTree({ meta: { name: "c", version: 1 }, frames: [frame] } as unknown as Catalog);
    const node = findNodeByPath(tree, ["frame", "can", "0x100", "signals", "0"])!;
    await render(<SignalView selectedNode={node} onEditSignal={noop} onRequestDeleteSignal={noop} />);
    expect(cellsWith("bg-success-text")).toEqual([4, 5, 6, 7]);
  });

  it("warns of an overlap by cells, not by start and length", async () => {
    const big = { name: "big", start_bit: 0, bit_length: 4, cells: [4, 5, 6, 7] };
    await render(<BitPreview numBytes={1} ranges={[big, { name: "little", start_bit: 0, bit_length: 4, cells: [0, 1, 2, 3] }]} />);
    expect(cellsWith("bg-danger-text")).toEqual([]);
    act(() => root.render(<BitPreview numBytes={1} ranges={[big, { name: "little", start_bit: 4, bit_length: 4, cells: [4, 5, 6, 7] }]} />));
    expect(cellsWith("bg-danger-text")).toEqual([4, 5, 6, 7]);
  });
});

describe("the signal dialog's bit preview", () => {
  let fields: SignalFields;
  let setFields: (next: SignalFields) => void;
  function Dialog() {
    [fields, setFields] = useState<SignalFields>({ name: "Nibble", startBit: 0, bitLength: 4 });
    return (
      <SignalEditDialog open ownerPath={["frame", "can", "0x100"]} fields={fields} setFields={setFields} editingIndex={null} onCancel={noop} onSave={noop} />
    );
  }

  it("follows the unsaved byte order and places a drag in it", async () => {
    api.frameLayout.mockResolvedValue(layoutOf());
    api.fieldCells.mockImplementation(async ({ byteOrder }) => (byteOrder === "little" ? [0, 1, 2, 3] : [4, 5, 6, 7]));
    api.fieldFromDrag.mockResolvedValue({ startBit: 1, bitLength: 2, cells: [5, 6] });
    await render(<Dialog />);
    expect(cellsWith("bg-success-text")).toEqual([4, 5, 6, 7]);

    await act(async () => setFields({ ...fields, byteOrder: "little" }));
    expect(cellsWith("bg-success-text")).toEqual([0, 1, 2, 3]);

    const cell = (bit: number) => [...document.querySelectorAll("[title]")].find((c) => c.textContent === String(bit))!;
    const mouse = (type: string, bit: number) => act(async () => void cell(bit).dispatchEvent(new MouseEvent(type, { bubbles: true })));
    await mouse("mousedown", 6);
    await mouse("mouseover", 5);
    expect(api.fieldFromDrag).toHaveBeenLastCalledWith({ byteLength: 1, order, byteOrder: "little", format: null }, 6, 5);
    expect(cellsWith("bg-warning-text")).toEqual([5, 6]);
    await mouse("mouseup", 5);
    expect(fields).toMatchObject({ startBit: 1, bitLength: 2 });
    expect(cellsWith("bg-warning-text")).toEqual([]);
  });
});
