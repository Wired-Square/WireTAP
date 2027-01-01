// @vitest-environment jsdom

import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Catalog } from "../types/catalogModel";
import type { UnsupportedFormat } from "../generated/UnsupportedFormat";
import { fixtureJson } from "./catalogGoldens";

const invoke = vi.hoisted(() => vi.fn(async () => null));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}), emit: vi.fn(async () => {}) }));
vi.mock("@tauri-apps/api/core", async (original) => ({ ...(await original<object>()), invoke }));
vi.mock("../hooks/useCatalogList", () => ({ useCatalogList: () => [] }));

const TOO_NEW: UnsupportedFormat = { kind: "tooNew", format: 99, newest: 1 };
const UNREADABLE: UnsupportedFormat = { kind: "unreadable" };
const PATH = "/decoders/test.toml";

/** What the crate says of a text, here the text itself. */
const formatOf = (text: string) => ({ tooNew: TOO_NEW, unreadable: UNREADABLE })[text];
let served: Catalog;
vi.mock("../api/catalog", async (original) => ({
  ...(await original<object>()),
  openCatalog: vi.fn(async (path: string) => path),
  migrateCatalog: vi.fn(async (toml: string) => ({ changed: false, toml, summary: [], unsupportedFormat: formatOf(toml) })),
  parseCatalog: vi.fn(async (toml: string) => ({ ...served, meta: { ...served.meta, unsupportedFormat: formatOf(toml) ?? null } })),
  diffCatalog: vi.fn(async () => null),
  frameLayout: vi.fn(async () => null),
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

const open = async (text: string, mode: "ui" | "text" = "ui") => {
  const { openCatalogWithMigration } = await import("../apps/catalog/io");
  const { original, migration } = await openCatalogWithMigration(text);
  await act(async () => {
    store().openSuccess(PATH, original, migration.unsupportedFormat);
    store().setMode(mode);
  });
  await settle();
};
const editors = () => buttons().filter((b) => !b.disabled && /^\+? ?(add|edit|delete|remove)\b/i.test(b.title || b.textContent!.trim()));
/** A few pages of each kind in the tree. */
const pages = () => {
  const kinds = new Map<string, string[][]>();
  const walk = (nodes: ReturnType<typeof store>["tree"]["nodes"]) =>
    nodes.forEach(({ type, path, children }) => {
      kinds.set(type, [...(kinds.get(type) ?? []), path]);
      walk(children ?? []);
    });
  walk(store().tree.nodes);
  return [...kinds.values()].flatMap((paths) => paths.slice(0, 3));
};
const editorsOnEveryPage = async () => {
  const found: string[] = [];
  for (const path of pages()) {
    await select(path);
    found.push(...editors().map((b) => `${path.join(".")}: ${b.title || b.textContent}`));
  }
  return found;
};
const save = () => (button("Save") ?? button("Save changes (unsaved)"))!;
const textArea = () => document.querySelector("textarea")!;

describe("a catalogue of a format this version doesn't know", () => {
  it.each(["uds", "uds-pack", "modbus", "serial", "sbrxxx"])("has no control that edits it on any kind of page of %s", async (name) => {
    served = fixtureJson<Catalog>(`catalog/${name}.catalog.json`);
    await open("known");
    expect(await editorsOnEveryPage()).not.toEqual([]);

    for (const text of ["tooNew", "unreadable"]) {
      await open(text);
      expect(pages().length).toBeGreaterThan(3);
      expect(await editorsOnEveryPage()).toEqual([]);
    }
  });

  it("can be read but not written when it is for a newer WireTAP", async () => {
    served = fixtureJson<Catalog>("catalog/modbus.catalog.json");
    await open("tooNew", "text");
    expect(document.body.textContent).toContain("Update WireTAP to edit it");
    expect(textArea().readOnly).toBe(true);
    expect(save().disabled).toBe(true);
  });

  it("is opened for review from a repository, and can't be saved over the local file", async () => {
    served = fixtureJson<Catalog>("catalog/modbus.catalog.json");
    await act(async () => store().setPendingRemoteUpdate({ path: PATH, localToml: "known", remoteToml: "tooNew", source: "repo" }));
    await settle();
    expect(store().content).toMatchObject({ toml: "tooNew", lastSavedToml: "known" });
    expect(document.body.textContent).toContain("Update WireTAP to edit it");
    expect(save().disabled).toBe(true);
  });

  it("is mended in Text mode when its number can't be read", async () => {
    served = fixtureJson<Catalog>("catalog/modbus.catalog.json");
    await open("unreadable", "text");
    expect(document.body.textContent).toContain("in Text mode");
    expect(textArea().readOnly).toBe(false);
    expect(save().disabled).toBe(false);

    await act(async () => store().setToml("tooNew"));
    await settle();
    expect(textArea().readOnly).toBe(false);

    await act(async () => store().setToml("known"));
    await settle();
    expect(document.body.textContent).not.toContain("in Text mode");
    await act(async () => store().setMode("ui"));
    await settle();
    expect(await editorsOnEveryPage()).not.toEqual([]);
  });
});
