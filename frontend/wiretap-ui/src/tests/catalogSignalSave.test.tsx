// @vitest-environment jsdom
//
// The signal dialog end to end: opened from a frame or mux case, filled in and
// saved. `signalSaves.json` keeps what was validated and sent; the Rust test
// `the_signal_dialogs_saves_validate_and_apply` puts both through the crate.

import { act, createElement, useEffect } from "react";
import { createRoot } from "react-dom/client";
import { describe, it, expect, vi } from "vitest";
import "../i18n";

const validated: unknown[] = [];
const sent: unknown[] = [];
vi.mock("../api/catalog", () => ({
  frameLayout: vi.fn(async () => null),
  validateSignalWs: vi.fn(async (input: unknown) => (validated.push(input), [])),
  editCatalogOps: vi.fn(async (toml: string, ops: unknown[]) => (sent.push(...ops), toml)),
}));
vi.mock("../hooks/useSettings", () => ({ useSettings: () => ({ settings: null }) }));

import SignalEditDialog from "../apps/catalog/dialogs/SignalEditDialog";
import { useCatalogForms } from "../apps/catalog/hooks/useCatalogForms";
import { useSignalHandlers } from "../apps/catalog/hooks/handlers/useSignalHandlers";
import { useCatalogEditorStore } from "../stores/catalogEditorStore";
import type { Catalog, Signal } from "../types/catalogModel";
import { expectGolden, fixtureJson, type GoldenCase } from "./catalogGoldens";

Object.assign(globalThis, {
  IS_REACT_ACT_ENVIRONMENT: true,
  ResizeObserver: class {
    observe() {}
    disconnect() {}
  },
});

type Open = { add: { idKey: string; ownerPath: string[] } } | { edit: { idKey: string; index: number; ownerPath: string[] } };

/** The editor's wiring of the dialog to its form state and handlers. */
function Harness({ open, onOpened }: { open: Open; onOpened: (closed: () => boolean) => void }) {
  const forms = useCatalogForms();
  const handlers = useSignalHandlers(forms);
  const catalog = useCatalogEditorStore((s) => s.tree.catalog);
  useEffect(() => {
    if ("add" in open) handlers.handleAddSignal(open.add.idKey, open.add.ownerPath);
    else {
      const { idKey, index, ownerPath } = open.edit;
      const signal = catalog!.frames.find((f) => f.key === idKey)!.signals[index] as Signal;
      handlers.handleEditSignal(idKey, index, signal, ownerPath);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  onOpened(() => !forms.editingSignal);
  return createElement(SignalEditDialog, {
    open: forms.editingSignal && !!forms.currentIdForSignal,
    ownerPath: forms.currentSignalPath,
    fields: forms.signalFields,
    setFields: forms.setSignalFields,
    editingIndex: forms.editingSignalIndex,
    onCancel: () => forms.setEditingSignal(false),
    onSave: handlers.handleSaveSignal,
  });
}

function type(input: HTMLInputElement, value: string) {
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
  input.dispatchEvent(new Event("input", { bubbles: true }));
}

/** Opens the dialog, types into name, start bit and length, and presses its save button. */
async function save(open: Open, typed: { name?: string; startBit?: string; bitLength?: string }) {
  validated.length = 0;
  sent.length = 0;
  const root = document.createElement("div");
  let closed = () => false;
  await act(async () => createRoot(root).render(createElement(Harness, { open, onOpened: (c) => (closed = c) })));
  const [name, startBit, bitLength] = [...root.querySelectorAll("input")];
  await act(async () => {
    if (typed.name !== undefined) type(name, typed.name);
    if (typed.startBit !== undefined) type(startBit, typed.startBit);
    if (typed.bitLength !== undefined) type(bitLength, typed.bitLength);
  });
  const button = [...root.querySelectorAll("button")].find((b) => /^(Add|Update) Signal$/.test(b.textContent ?? ""))!;
  await act(async () => button.click());
  return { button: button.textContent, validated: [...validated], ops: [...sent], closed: closed() };
}

const cases: { name: string; input: { fixture: string } & Record<string, any> }[] = [
  { name: "Adding a signal to a UDS frame", input: { fixture: "catalog/uds.toml", open: { add: { idKey: "pack_voltage", ownerPath: ["frame", "uds", "pack_voltage"] } }, typed: { name: "Temp", startBit: "16", bitLength: "8" } } },
  { name: "Adding a signal to a CAN frame", input: { fixture: "catalog/uds.toml", open: { add: { idKey: "0x100", ownerPath: ["frame", "can", "0x100"] } }, typed: { name: "Temp", startBit: "16", bitLength: "8" } } },
  { name: "Updating an existing signal unchanged", input: { fixture: "catalog/uds.toml", open: { edit: { idKey: "0x100", index: 0, ownerPath: ["frame", "can", "0x100"] } }, typed: {} } },
  { name: "Adding a signal to a mux case", input: { fixture: "catalog/report-edges.toml", open: { add: { idKey: "0x18FF0010", ownerPath: ["frame", "can", "0x18FF0010", "mux", "0-3"] } }, typed: { name: "Spare", startBit: "16", bitLength: "8" } } },
];

describe("the signal dialog", () => {
  it("saves what it was given and closes, matching signalSaves.json", async () => {
    useCatalogEditorStore.setState((s) => ({ tree: { ...s.tree, catalog: fixtureJson<Catalog>("catalog/uds.catalog.json") } }));
    const golden: GoldenCase[] = [];
    for (const { name, input } of cases) {
      const result = await save(input.open, input.typed);
      expect(result.ops).toHaveLength(1);
      expect(result.closed).toBe(true);
      golden.push({ name, input, expected: result });
    }
    await expectGolden("signalSaves.json", golden);
  });

  it("sends a bit length of 0 to the validator as 0, for it to refuse", async () => {
    useCatalogEditorStore.setState((s) => ({ tree: { ...s.tree, catalog: fixtureJson<Catalog>("catalog/uds.catalog.json") } }));
    const result = await save({ add: { idKey: "0x100", ownerPath: ["frame", "can", "0x100"] } }, { name: "Temp", startBit: "16", bitLength: "0" });
    expect(result.validated).toMatchObject([{ bit_length: 0 }]);
  });
});
