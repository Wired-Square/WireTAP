// @vitest-environment jsdom

import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Catalog, Frame } from "../types/catalogModel";
import { fixtureJson } from "./catalogGoldens";

const nativeEvents = new Map<string, () => void>();
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async (name: string, handler: () => void) => {
    nativeEvents.set(name, handler);
    return () => void (nativeEvents.get(name) === handler && nativeEvents.delete(name));
  }),
  emit: vi.fn(async () => {}),
}));
vi.mock("@tauri-apps/api/core", async (original) => ({ ...(await original<object>()), invoke: vi.fn(async () => null) }));
vi.mock("../hooks/useCatalogList", () => ({ useCatalogList: () => [] }));

let served: Catalog;
vi.mock("../api/catalog", async (original) => ({
  ...(await original<object>()),
  parseCatalog: vi.fn(async () => served),
  frameLayout: vi.fn(async () => null),
}));

let panelWidth = 1200;
const observers = new Set<{ callback: ResizeObserverCallback; nodes: Element[] }>();
vi.stubGlobal("ResizeObserver", class {
  entry = { callback: (() => {}) as ResizeObserverCallback, nodes: [] as Element[] };
  constructor(callback: ResizeObserverCallback) {
    this.entry.callback = callback;
    observers.add(this.entry);
  }
  observe(node: Element) { this.entry.nodes.push(node); }
  unobserve() {}
  disconnect() { observers.delete(this.entry); }
});

const { default: i18n } = await import("../i18n");
const { FALLBACK_LANGUAGE, PSEUDO_LANGUAGE } = await import("../locales");
const { default: CatalogEditor } = await import("../apps/catalog/CatalogEditor");
const { useCatalogEditorStore } = await import("../stores/catalogEditorStore");

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
Element.prototype.scrollIntoView ??= () => {};

const store = () => useCatalogEditorStore.getState();
const sidebar = () => document.querySelector("aside");
const searchBox = () => document.querySelector<HTMLInputElement>("#catalog-tree-search")!;
const byTitle = (title: string) => document.querySelector<HTMLButtonElement>(`button[title="${title}"]`);
const menuButton = () => byTitle("Show the file's contents");
const named = (selector: string, text: string) =>
  [...document.querySelectorAll<HTMLElement>(selector)].find((el) => el.textContent === text)!;
const rows = () => [...sidebar()!.querySelectorAll<HTMLElement>("div.cursor-pointer")];
const rowTexts = () => rows().map((row) => row.textContent);
const row = (text: string) => rows().find((r) => r.textContent!.includes(text))!;

const click = (el: Element) =>
  act(async () => {
    el.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, cancelable: true }));
    el.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true }));
  });
const press = (el: Element, key: string, init: KeyboardEventInit = {}) =>
  act(async () => void el.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...init })));
const search = (text: string) =>
  act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(searchBox(), text);
    searchBox().dispatchEvent(new Event("input", { bubbles: true }));
  });
const resize = (width: number) =>
  act(async () => {
    panelWidth = width;
    for (const { callback, nodes } of [...observers]) {
      if (nodes.some((n) => n.matches("[data-panel] > *"))) {
        callback([{ contentRect: { width } } as ResizeObserverEntry], {} as ResizeObserver);
      }
    }
  });

describe("the Catalogue Editor's sidebar", () => {
  let root: Root;

  async function open(catalog: Catalog, width = 1200) {
    served = catalog;
    panelWidth = width;
    const host = document.createElement("div");
    host.dataset.panel = "";
    document.body.append(host);
    root = createRoot(host);
    act(() => store().openSuccess("/decoders/test.toml", "x"));
    await act(async () => root.render(<CatalogEditor />));
    await act(async () => void (await vi.advanceTimersByTimeAsync(200)));
  }

  beforeEach(() => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(() => ({ width: panelWidth, left: 0, right: 0, top: 0, bottom: 0, height: 0 }) as DOMRect);
  });

  afterEach(async () => {
    act(() => root.unmount());
    document.body.innerHTML = "";
    vi.restoreAllMocks();
    vi.useRealTimers();
    await i18n.changeLanguage(FALLBACK_LANGUAGE);
  });

  const modbus = () => fixtureJson<Catalog>("catalog/modbus.catalog.json");
  const uds = () => fixtureJson<Catalog>("catalog/uds.catalog.json");
  const serial = () => fixtureJson<Catalog>("catalog/serial.catalog.json");

  describe("the tree", () => {
    it("opens a file of one protocol with its frames listed, under a heading that counts them", async () => {
      const catalog = modbus();
      await open(catalog);
      const headings = rowTexts();
      expect(headings[0]).toBe("About this file");
      expect(headings[1]).toBe(`Frames (Modbus)${catalog.frames.length}`);
      expect(headings[headings.length - 1]).toBe("Nodes");
      expect(headings).toHaveLength(3 + catalog.frames.length);
    });

    it("gives each protocol a closed row in a file with two", async () => {
      await open(uds());
      expect(rowTexts()).toEqual(["About this file", "Frames (CAN)3", "Frames (UDS)2", "Nodes"]);
    });

    it("selects and expands by the paths of the file", async () => {
      await open(uds());
      await click(row("Frames (UDS)"));
      expect(store().tree.selectedPath).toEqual(["frame", "uds"]);
      await click(row("Frames (UDS)").querySelector("button")!);
      expect([...store().tree.expandedIds]).toEqual(["frame.uds"]);
      await click(row("vin"));
      expect(store().tree.selectedPath).toEqual(["frame", "uds", "vin"]);
    });

    it("names its rows in the UI language", async () => {
      await i18n.changeLanguage(PSEUDO_LANGUAGE);
      await open(serial());
      expect(rowTexts()[0]).toBe("⟦About this file⟧");
      expect(rowTexts()[1]).toContain("⟦Frames (⟦Serial⟧)⟧");
    });

    it("has no view tabs, collapse button or separate add buttons", async () => {
      await open(modbus());
      expect(sidebar()!.querySelector('[role="tab"]')).toBeNull();
      expect(byTitle("Collapse sidebar")).toBeNull();
      expect(byTitle("Add new node")).toBeNull();
    });

    it("keeps the protocol badge beside expand all and collapse all", async () => {
      await open(modbus());
      const badge = byTitle("Show only Modbus frames")!;
      expect(badge.textContent).toBe("Modbus");
      const header = sidebar()!.firstElementChild!;
      for (const button of [badge, byTitle("Expand all")!, byTitle("Collapse all")!]) expect(header.contains(button)).toBe(true);
    });
  });

  describe("a frame row", () => {
    const badge = (text: string) => [...sidebar()!.querySelectorAll(".badge")].find((b) => b.textContent === text)!;
    const frame = (rest: Partial<Frame>) => ({ length: 8, signals: [], ...rest }) as Frame;
    const catalogOf = (...frames: Frame[]) => ({ ...modbus(), frames, nodes: [] }) as Catalog;

    it("shows a CAN id as a badge in CAN's tone, then the name and the note", async () => {
      await open(catalogOf(
        frame({ key: "0x0E0", frameId: 0xe0, protocol: "can", name: "Pack", isExtended: true, notes: ["Every second"], copyFrom: "0x100" }),
        frame({ key: "0x100", frameId: 0x100, protocol: "can" }),
      ));
      expect(badge("0x000000E0").className).toContain("badge--success");
      expect(row("Pack").textContent).toBe("0x000000E0PackEvery second");
      expect(row("0x100").textContent).toBe("0x100");
      expect(row("Pack").querySelectorAll("svg")).toHaveLength(1);
      expect(row("0x100").querySelector("svg")).toBeNull();
    });

    it("shows a serial id in Serial's tone, and a frame keyed by name by its name alone", async () => {
      await open(serial());
      expect(badge("0x020").className).toContain("badge--purple");
      expect(row("heartbeat").textContent).toBe("heartbeat");
      expect(row("heartbeat").querySelector(".badge")).toBeNull();
    });

    it("keeps a register's colour by its type, without the protocol icon", async () => {
      await open(modbus());
      expect(badge("0x1388").className).toContain("badge--success");
      expect(badge("0x32F9").className).toContain("badge--primary");
      expect(badge("0x32F9").getAttribute("title")).toBe("holding");
      expect(row("0x32DDbattery_power").querySelectorAll("svg")).toHaveLength(1);
    });

    it("follows the panel's numbering", async () => {
      await open(modbus());
      await click([...document.querySelectorAll("button")].find((b) => b.textContent?.includes("Auto"))!);
      expect(badge("13049")).toBeDefined();
    });

    it("shows a UDS request", async () => {
      await open(uds());
      act(() => store().toggleExpanded("frame.uds"));
      expect(row("vin").textContent).toBe("22 F1 90vin");
      expect(row("vin").querySelector(".badge")).not.toBeNull();
    });
  });

  describe("Add", () => {
    it("offers a frame and a node from one button", async () => {
      await open(modbus());
      await click(named("button", "Add"));
      expect([...document.querySelectorAll('[role="menuitem"]')].map((i) => i.textContent)).toEqual(["Frame", "Node"]);
      await click(named('[role="menuitem"]', "Node"));
      expect(store().ui.dialogs.addNode).toBe(true);
    });

    it("opens the frame form", async () => {
      await open(modbus());
      await click(named("button", "Add"));
      await click(named('[role="menuitem"]', "Frame"));
      expect(document.querySelector("main")!.textContent).toContain("Add Frame");
    });
  });

  describe("search", () => {
    it("leaves the matches and their ancestors, open, and counts them", async () => {
      await open(modbus());
      await search("13049");
      expect(rowTexts()).toEqual(["Frames (Modbus)1", "0x32F90x32F9", "0x32F9Mode(0:16)"]);
      expect(sidebar()!.querySelector('[role="status"]')!.textContent).toBe("1/2");
    });

    it("steps with Enter and Shift+Enter, exact numbers first", async () => {
      await open(modbus());
      await search("100");
      const first = store().tree.selectedPath;
      expect(first).toEqual(["frame", "modbus", "100"]);
      await press(searchBox(), "Enter");
      expect(store().tree.selectedPath).toEqual(["frame", "modbus", "100", "signals", "0"]);
      await press(searchBox(), "Enter", { shiftKey: true });
      expect(store().tree.selectedPath).toEqual(first);
    });

    it("brings back what was expanded when it is cleared", async () => {
      await open(modbus());
      act(() => store().toggleExpanded("node"));
      const before = rowTexts();
      await search("13049");
      await click(row("Frames (Modbus)").querySelector("button")!);
      expect(rowTexts()).toEqual(["Frames (Modbus)1"]);
      await press(searchBox(), "Escape");
      expect(searchBox().value).toBe("");
      expect(rowTexts()).toEqual(before);
    });

    it("says so when nothing matches", async () => {
      await open(modbus());
      await search("zzz");
      expect(rows()).toEqual([]);
      expect(sidebar()!.textContent).toContain("No results");
      expect(sidebar()!.textContent).not.toContain("No structure to display");
    });

    it("counts only the protocol on show", async () => {
      await open(uds());
      await search("22F190");
      expect(store().ui.find.matches).toHaveLength(2);
      act(() => store().setSelectedProtocol("uds"));
      expect(store().ui.find.matches).toEqual([["frame", "uds", "vin"]]);
    });

    it("leaves the selection alone when the file is edited", async () => {
      await open(modbus());
      await search("13049");
      act(() => store().setSelectedPath(["meta"]));
      act(() => store().setTreeData({ nodes: [...store().tree.nodes], catalog: store().tree.catalog }));
      expect(store().tree.selectedPath).toEqual(["meta"]);
    });
  });

  describe("a node's page", () => {
    const page = () => document.querySelector("main")!;
    const cards = () => [...page().querySelectorAll<HTMLElement>(".card")].filter((c) => c.querySelector('[title="Edit frame"]'));
    const ids = () => cards().map((c) => c.querySelector(".font-medium")!.textContent!.replace("🔖", ""));
    const inCard = (i: number, title: string) => cards()[i].querySelector(`[title="${title}"]`)!;
    const withCanFrames = () => {
      const catalog = uds();
      for (const f of catalog.frames) {
        if (f.protocol === "can" && !f.tunnel) f.transmitter = "BMS";
        if (f.key === "pack_voltage") f.udsNode = "BMS";
      }
      return { ...catalog, frames: [...catalog.frames].reverse() };
    };
    const openNode = async (catalog: Catalog) => {
      await open(catalog);
      await act(async () => store().setSelectedPath(["node", "BMS"]));
    };

    it("lists an ECU's UDS frames by request and key, without naming the one protocol", async () => {
      await openNode(uds());
      expect(ids()).toEqual(["22 F1 90(vin)"]);
      expect(page().textContent).toContain("CAN and UDS frames (1)");
      expect(page().textContent).not.toContain("pack_voltage");
    });

    it("lists CAN frames then UDS frames, each by id, and names the protocol when it has both", async () => {
      await openNode(withCanFrames());
      expect(ids()).toEqual(["CAN100(256)", "CAN0022F190(2290064)", "UDS22 01 00(pack_voltage)", "UDS22 F1 90(vin)"]);
    });

    it("edits and deletes a UDS frame by its own path, not the CAN frame sharing its number", async () => {
      await openNode(withCanFrames());
      await click(inCard(3, "Delete frame"));
      expect(store().ui.dialogs).toMatchObject({ deleteGeneric: true, deleteCanFrame: false });
      expect(store().ui.dialogPayload.genericPathToDelete).toEqual(["frame", "uds", "vin"]);
      act(() => store().closeDialog("deleteGeneric"));
      await click(inCard(1, "Delete frame"));
      expect(store().ui.dialogPayload.idToDelete).toBe("0x22F190");
      act(() => store().closeDialog("deleteCanFrame"));
      await click(inCard(3, "Edit frame"));
      expect(store().tree.selectedPath).toEqual(["frame", "uds", "vin"]);
    });

    it("deletes a UDS frame's signal from that frame", async () => {
      await openNode(uds());
      await click(inCard(0, "Delete signal"));
      expect(store().ui.dialogPayload.signalToDelete).toMatchObject({ index: 0, signalsParentPath: ["frame", "uds", "vin"] });
    });

    it("adds a UDS frame for the ECU", async () => {
      await openNode(uds());
      await click(byTitle("Add UDS frame")!);
      expect([...page().querySelectorAll("input, select")].map((el) => (el as HTMLInputElement).value)).toContain("BMS");
    });

    it("offers no UDS frame in a catalogue without UDS", async () => {
      await open(serial());
      await act(async () => store().setSelectedPath(["node", "Controller"]));
      expect(byTitle("Add CAN frame")).not.toBeNull();
      expect(byTitle("Add UDS frame")).toBeNull();
    });
  });

  describe("in a narrow panel", () => {
    it("is replaced by a menu button after the app icon", async () => {
      await open(modbus(), 719);
      expect(sidebar()).toBeNull();
      const button = menuButton()!;
      expect(button.getAttribute("aria-expanded")).toBe("false");
      const bar = [...button.parentElement!.children];
      expect(bar[0].tagName.toLowerCase()).toBe("svg");
      expect(bar.indexOf(button)).toBe(2);
      await resize(720);
      expect(sidebar()).not.toBeNull();
      expect(menuButton()).toBeNull();
    });

    it("opens on the search box, and Escape returns to the button", async () => {
      await open(modbus(), 500);
      await click(menuButton()!);
      expect(menuButton()!.getAttribute("aria-expanded")).toBe("true");
      expect(document.activeElement).toBe(searchBox());
      expect(document.querySelector("main")!.hasAttribute("inert")).toBe(true);
      await press(searchBox(), "Escape");
      expect(sidebar()).toBeNull();
      expect(document.activeElement).toBe(menuButton());
    });

    it("closes on selecting a row, not on expanding one or stepping the search", async () => {
      await open(modbus(), 500);
      await click(menuButton()!);
      await click(row("Nodes").querySelector("button")!);
      await search("13049");
      await press(searchBox(), "Enter");
      expect(sidebar()).not.toBeNull();
      await click(row("Mode"));
      expect(sidebar()).toBeNull();
      expect(store().tree.selectedPath).toEqual(["frame", "modbus", "0x32F9", "signals", "0"]);
    });

    it("closes on a press outside it, in the page or the top bar", async () => {
      await open(modbus(), 500);
      for (const outside of [() => document.querySelector(".bg-black\\/50")!, () => byTitle("Save")!.parentElement!]) {
        await click(menuButton()!);
        await click(searchBox());
        expect(sidebar()).not.toBeNull();
        await click(outside());
        expect(sidebar()).toBeNull();
      }
    });

    it("toggles from its button", async () => {
      await open(modbus(), 500);
      await click(menuButton()!);
      await click(menuButton()!);
      expect(sidebar()).toBeNull();
    });

    it("stays for its own Add menu, and closes once Node is chosen, leaving focus in the dialog", async () => {
      await open(modbus(), 500);
      await click(menuButton()!);
      await click(named("button", "Add"));
      expect(sidebar()).not.toBeNull();
      await click(named('[role="menuitem"]', "Node"));
      expect(sidebar()).toBeNull();
      expect(document.querySelector('[role="dialog"]')!.contains(document.activeElement)).toBe(true);
    });

    it("closes only the Add menu on the first Escape", async () => {
      await open(modbus(), 500);
      await click(menuButton()!);
      await click(named("button", "Add"));
      await press(document.activeElement!, "Escape");
      expect(document.querySelector('[role="menu"]')).toBeNull();
      expect(sidebar()).not.toBeNull();
    });

    it("does not come back open after the panel was wide", async () => {
      await open(modbus(), 500);
      await click(menuButton()!);
      await resize(900);
      await resize(500);
      expect(sidebar()).toBeNull();
    });

    it("keeps its layout while the panel is behind another tab", async () => {
      await open(modbus());
      await resize(0);
      expect(sidebar()).not.toBeNull();
    });

    it("opens for the Find menu", async () => {
      await open(modbus(), 500);
      await act(async () => nativeEvents.get("menu-find")!());
      expect(document.activeElement).toBe(searchBox());
      await resize(900);
      searchBox().blur();
      await act(async () => nativeEvents.get("menu-find")!());
      expect(document.activeElement).toBe(searchBox());
    });

    it("has neither the sidebar nor the button in Text Mode", async () => {
      await open(modbus(), 500);
      await click(menuButton()!);
      act(() => store().setMode("text"));
      expect(sidebar()).toBeNull();
      expect(menuButton()).toBeNull();
      act(() => store().setMode("ui"));
      expect(sidebar()).toBeNull();
      expect(menuButton()).not.toBeNull();
    });
  });
});
