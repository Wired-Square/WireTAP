// @vitest-environment jsdom

import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Catalog, NodeDef } from "../types/catalogModel";
import { fixtureJson } from "./catalogGoldens";

const invoke = vi.hoisted(() => vi.fn(async () => null));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}), emit: vi.fn(async () => {}) }));
vi.mock("@tauri-apps/api/core", async (original) => ({ ...(await original<object>()), invoke }));
vi.mock("../hooks/useCatalogList", () => ({ useCatalogList: () => [] }));

let served: Catalog;
let refusal: string | null = null;
const edits = vi.hoisted(() => vi.fn());
vi.mock("../api/catalog", async (original) => ({
  ...(await original<object>()),
  parseCatalog: vi.fn(async () => served),
  diffCatalog: vi.fn(async () => null),
  frameLayout: vi.fn(async () => null),
  editCatalogOps: edits,
}));

await import("../i18n");
const { default: CatalogEditor } = await import("../apps/catalog/CatalogEditor");
const { useCatalogEditorStore } = await import("../stores/catalogEditorStore");

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
vi.stubGlobal("ResizeObserver", class { observe() {} unobserve() {} disconnect() {} });
Element.prototype.scrollIntoView ??= () => {};

const store = () => useCatalogEditorStore.getState();
const settle = () => act(async () => void (await vi.advanceTimersByTimeAsync(400)));
const buttons = () => [...document.querySelectorAll("button")];
const button = (name: string) => buttons().find((b) => b.title === name || b.textContent === name);
const click = (el: Element) => act(async () => el.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true })));
const select = (path: string[]) => act(async () => store().setSelectedPath(path));

let root: Root;
beforeEach(async () => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root.render(<CatalogEditor />));
});
afterEach(() => {
  act(() => root.unmount());
  document.body.innerHTML = "";
  vi.useRealTimers();
});

const open = async (catalog: Catalog, node: string) => {
  served = catalog;
  await act(async () => {
    store().openSuccess("/decoders/test.toml", "x");
    store().setMode("ui");
  });
  await settle();
  await select(["node", node]);
};
const modbus = (inverter: Partial<NodeDef> = {}): Catalog => {
  const catalog = fixtureJson<Catalog>("catalog/modbus.catalog.json");
  return { ...catalog, nodes: catalog.nodes!.map((n) => (n.name === "Inverter" ? { ...n, ...inverter } : n)) };
};
const dialog = () => document.querySelector('[role="dialog"]')!;
const addressField = () => document.querySelector<HTMLInputElement>('[role="dialog"] input[type="number"]')!;
const type = (el: HTMLInputElement, text: string) =>
  act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(el, text);
    el.dispatchEvent(new Event("input", { bubbles: true }));
  });
const saveNode = async () => {
  await click(button("Save Changes")!);
  return edits.mock.lastCall![1] as { op: string }[];
};

beforeEach(() => {
  refusal = null;
  edits.mockReset().mockImplementation(async (toml: string) => {
    if (refusal) throw new Error(refusal);
    return toml;
  });
});

describe("a node with a device address", () => {
  it("lists its registers and its CAN frames, and can be given either", async () => {
    const can = fixtureJson<Catalog>("catalog/uds.catalog.json").frames.find((f) => f.protocol === "can")!;
    const catalog = modbus();
    await open({ ...catalog, frames: [...catalog.frames, { ...can, transmitter: "Inverter" }] }, "Inverter");
    expect(document.body.textContent).toContain("Registers and frames (2)");
    expect(document.body.textContent).toContain("Alive");
    expect(button("Add Register")).toBeDefined();
    expect(button("Add CAN frame")).toBeDefined();
  });

  it("is still a slave in a file of registers only", async () => {
    await open(modbus(), "Inverter");
    expect(document.body.textContent).toContain("Registers on this Slave (1)");
    expect(button("Add CAN frame")).toBeUndefined();
  });

  it("says that deleting it deletes its device description, when it has one", async () => {
    await open(modbus(), "Inverter");
    await click(button("Delete")!);
    expect(dialog().textContent).not.toContain("device description");
    await act(async () => store().closeDialog("deleteNode"));

    await open(modbus({ device: { kind: "inverter" } as NodeDef["device"] }), "Inverter");
    await click(button("Delete")!);
    expect(dialog().textContent).toContain("device description");
  });
});

describe("a node's address", () => {
  const rename = expect.objectContaining({ op: "RenameKey", managedKeys: ["notes"] });
  const openForm = async (inverter: Partial<NodeDef> = {}) => {
    await open(modbus(inverter), "Inverter");
    await click(button("Edit")!);
  };

  it("is moved by its own op, so that its registers follow", async () => {
    await openForm();
    await type(addressField(), "9");
    expect(await saveNode()).toEqual([rename, { op: "SetNodeAddress", node: "Inverter", address: 9 }]);
  });

  it("is removed when it is cleared, and not touched when it is left", async () => {
    await openForm();
    expect(await saveNode()).toEqual([rename]);
    await openForm();
    await type(addressField(), "");
    expect(await saveNode()).toEqual([rename, { op: "SetNodeAddress", node: "Inverter", address: null }]);
  });

  it("shows why it can't be changed, and keeps the form open", async () => {
    await openForm();
    await type(addressField(), "7");
    refusal = "node 'Meter' already has address 7";
    await saveNode();
    expect(dialog().textContent).toContain(refusal);
  });

  it("is shown and kept when it can't be read, until it is removed or replaced", async () => {
    const unreadable = { deviceAddress: null, unreadableAddress: '"three"' };
    await openForm(unreadable);
    expect(dialog().textContent).toContain('"three"');
    expect(await saveNode()).toEqual([rename]);

    await openForm(unreadable);
    await click(button("Remove address")!);
    expect(dialog().textContent).not.toContain('"three"');
    expect(await saveNode()).toEqual([rename, { op: "SetNodeAddress", node: "Inverter", address: null }]);

    await openForm(unreadable);
    await type(addressField(), "4");
    expect(await saveNode()).toEqual([rename, { op: "SetNodeAddress", node: "Inverter", address: 4 }]);
  });
});

describe("the validation dialog", () => {
  it("shows notes apart from issues, in a valid file too", async () => {
    await open(modbus(), "Inverter");
    await act(async () => {
      store().setValidation([], true, [{ field: "node.Inverter.device.batery", message: "not a key of a device" }]);
      store().openDialog("validationErrors");
    });
    expect(dialog().textContent).toContain("valid and ready");
    expect(dialog().textContent).toContain("Not errors");
    expect(dialog().textContent).toContain("node.Inverter.device.batery");
  });
});
