// @vitest-environment jsdom

import { act, type ComponentProps } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, describe, it, expect, vi } from "vitest";
import "../i18n";

const ops: unknown[] = [];
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}), emit: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(async () => ({})) }));
vi.mock("../api/catalog", () => ({
  frameLayout: vi.fn(async () => null),
  validateChecksumWs: vi.fn(async () => []),
  editCatalog: vi.fn(async (toml: string, op: unknown) => (ops.push(op), toml)),
}));
vi.mock("../hooks/useResolvedByteIndices", () => ({
  useResolvedByteIndices: () => (index: number, length: number) => (index < 0 ? index + length : index),
}));

import CatalogDialogs from "../apps/catalog/components/CatalogDialogs";
import { useCatalogForms } from "../apps/catalog/hooks/useCatalogForms";
import { useSignalHandlers } from "../apps/catalog/hooks/handlers/useSignalHandlers";
import { catalogToTree } from "../apps/catalog/tree/catalogToTree";
import CANFrameView from "../apps/catalog/views/CANFrameView";
import type { Catalog, Frame } from "../types/catalogModel";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const noop = () => {};
const frame = { key: "0x103", frameId: 0x103, protocol: "can", length: 8, signals: [] } as Frame;
const [, frameSection] = catalogToTree({ meta: { name: "c", version: 1 }, frames: [frame] } as unknown as Catalog);
const selectedNode = frameSection.children![0].children![0];

function Harness() {
  const forms = useCatalogForms();
  const handlers = useSignalHandlers(forms);
  const dialogProps = { ...forms, selectedNode, catalogContent: "", catalogPath: null, handlers };
  return (
    <>
      <CANFrameView
        selectedNode={selectedNode}
        editingSignal={false}
        onAddSignal={noop}
        onEditSignal={noop}
        onRequestDeleteSignal={noop}
        onAddMux={noop}
        onAddChecksum={handlers.handleAddChecksum}
      />
      <CatalogDialogs {...(dialogProps as unknown as ComponentProps<typeof CatalogDialogs>)} />
    </>
  );
}

const button = (text: string) => [...document.querySelectorAll("button")].find((b) => b.textContent === text);
const click = (text: string) => act(async () => button(text)!.click());

describe("a CAN frame with no checksum", () => {
  let root: Root;
  afterEach(() => act(() => root.unmount()));

  it("can be given its first one from the frame view", async () => {
    root = createRoot(document.body.appendChild(document.createElement("div")));
    await act(async () => root.render(<Harness />));

    expect(button("+ Checksum"), "the frame view has no control that adds a checksum").toBeDefined();
    await click("+ Checksum");
    expect(document.querySelector('[role="dialog"]')?.textContent).toContain("Add Checksum");

    const name = document.querySelector<HTMLInputElement>('input[placeholder="e.g., frame_checksum"]')!;
    await act(async () => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(name, "crc");
      name.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await click("Add Checksum");

    expect(ops).toEqual([
      expect.objectContaining({
        op: "UpsertArrayItem",
        arrayPath: ["frame", "can", "0x103", "checksum"],
        index: undefined,
        value: expect.objectContaining({ name: "crc", start_byte: -1, calc_start_byte: 0, calc_end_byte: -1 }),
      }),
    ]);
  });
});
