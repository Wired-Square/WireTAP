// @vitest-environment jsdom
// The Rust half is `catalog_follow::tests`.

import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import type { Catalog, Signal } from "../types/catalogModel";
import type { CatalogFileState } from "../generated/CatalogFileState";

const PATH = "/decoders/pack.toml";
/** The file on disk: its signals' names, by frame id. */
let file: Record<number, string[]> = {};

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke, Channel: class {} }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}), emit: vi.fn(async () => {}) }));
vi.mock("../utils/subscriberId", () => ({ subscriberIdFor: (appName: string) => `main_${appName}` }));
vi.mock("../api/store", () => ({
  storeGet: vi.fn(async () => null),
  storeSet: vi.fn(async () => undefined),
  storeDelete: vi.fn(async () => undefined),
}));

await import("../i18n");
const { useDecoderStore } = await import("../stores/decoderStore");
const { useDashboardStore } = await import("../stores/dashboardStore");
const { useQueryStore } = await import("../apps/query/stores/queryStore");
const { useSessionCatalog } = await import("../hooks/useSessionCatalog");
const { default: CatalogFileNotice } = await import("../components/CatalogFileNotice");
const { wsTransport } = await import("../services/wsTransport");
const { MsgType, HEADER_SIZE, PROTOCOL_VERSION } = await import("../services/wsProtocol");

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const parsed = (text: string): Catalog =>
  ({
    meta: { name: "pack", version: 1 },
    protocol: "can",
    frames: Object.entries(JSON.parse(text) as typeof file).map(([id, names]) => ({
      key: id,
      frameId: Number(id),
      protocol: "can",
      length: 8,
      isExtended: false,
      signals: names.map((name, i) => ({ name, startBit: i * 8, bitLength: 8 }) as Signal),
    })),
  }) as unknown as Catalog;

const LOADS: CatalogFileState = { error: null, unsupportedFormat: null };
let fileState = LOADS;
const attaches: string[] = [];
const ops: string[] = [];
vi.spyOn(wsTransport, "command").mockImplementation((async (op: string, params: Record<string, string>) => {
  ops.push(op);
  if (op === "catalog.fileState") return fileState;
  if (op === "catalog.polls") return [];
  if (op === "catalog.parse") return parsed(params.content);
  if (op === "catalog.attach") {
    attaches.push(params.subscriber);
    return { attached: true, frames: 1, catalog: parsed(params.content) };
  }
  throw new Error(`unexpected ${op}`);
}) as typeof wsTransport.command);

const pushes = new Set<(path: string, state: CatalogFileState) => void>();
const reconnects = new Set<() => void>();
vi.spyOn(wsTransport, "onGlobalMessage").mockImplementation((msgType, handler) => {
  if (msgType !== MsgType.CatalogChanged) return () => {};
  const push = (path: string, state: CatalogFileState) => {
    const json = new TextEncoder().encode(JSON.stringify({ path, state }));
    const buf = new Uint8Array(HEADER_SIZE + json.length);
    buf.set([PROTOCOL_VERSION << 4, msgType, 0, 0]);
    buf.set(json, HEADER_SIZE);
    handler(new DataView(buf.buffer, HEADER_SIZE), buf.buffer);
  };
  pushes.add(push);
  return () => pushes.delete(push);
});
vi.spyOn(wsTransport, "onReconnect").mockImplementation((listener) => {
  reconnects.add(listener);
  return () => reconnects.delete(listener);
});

const settle = () => act(() => new Promise((resolve) => setTimeout(resolve, 10)));
const changed = async (path: string, state: Partial<CatalogFileState> = {}) => {
  await act(async () => pushes.forEach((push) => push(path, { ...LOADS, ...state })));
  await settle();
};

function App({ name, sessionId }: { name: "decoder" | "dashboard"; sessionId?: string }) {
  const decoder = useDecoderStore();
  const dashboard = useDashboardStore();
  const { loadCatalog, loadCatalogForSession, setCatalogPath } = name === "decoder" ? decoder : dashboard;
  const state = useSessionCatalog({
    label: name,
    sessionId,
    catalogPath: PATH,
    sessionCatalogPath: sessionId && PATH,
    loadCatalog,
    loadCatalogForSession,
    setCatalogPath,
  });
  return <CatalogFileNotice state={state} />;
}

let root: Root;
let host: HTMLElement;
const open = async (sessionId?: string) => {
  await act(async () =>
    root.render(
      <>
        <App name="decoder" sessionId={sessionId} />
        <App name="dashboard" sessionId={sessionId} />
      </>,
    ),
  );
  await settle();
};

const decoderSignals = () => [...useDecoderStore.getState().frames.values()].flatMap((f) => f.signals.map((s) => s.name));
const dashboardSignals = () => [...useDashboardStore.getState().frames.values()].flatMap((f) => f.signals.map((s) => s.name));

beforeEach(() => {
  invoke.mockImplementation(async (cmd: string) => (cmd === "open_catalog" ? JSON.stringify(file) : null));
  file = { 256: ["Volts"], 512: ["Temp"] };
  fileState = LOADS;
  attaches.length = ops.length = 0;
  useDecoderStore.setState({ catalogPath: PATH, selectedFrames: new Set(), frames: new Map() });
  useDashboardStore.setState({ catalogPath: PATH, panels: [] });
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
});

describe("a catalogue file that changes", () => {
  it.each([undefined, "f_1"])("reloads the Decoder and the Dashboard, on session %s", async (sessionId) => {
    await open(sessionId);
    expect(decoderSignals()).toEqual(["Volts", "Temp"]);
    attaches.length = 0;

    file = { 256: ["Amps"], 512: ["Temp"] };
    await changed(PATH);

    expect(decoderSignals()).toEqual(["Amps", "Temp"]);
    expect(dashboardSignals()).toEqual(["Amps", "Temp"]);
    expect([...attaches].sort()).toEqual(sessionId ? ["main_dashboard", "main_decoder"] : []);
  });

  it("keeps the Decoder's selection and the Dashboard's panels", async () => {
    await open("f_1");
    useDecoderStore.getState().deselectAllFrames();
    useDecoderStore.getState().toggleFrameSelection("can:256");
    const panel = useDashboardStore.getState().addPanel("line-chart");
    useDashboardStore.getState().addSignalToPanel(panel, 256, "Volts");
    const { panels } = useDashboardStore.getState();

    file = { 256: ["Volts", "Amps"], 512: ["Temp"] };
    await changed(PATH);

    expect(dashboardSignals()).toContain("Amps");
    expect([...useDecoderStore.getState().selectedFrames]).toEqual(["can:256"]);
    expect(useDashboardStore.getState().panels).toBe(panels);
  });

  it("leaves apps on another file alone", async () => {
    await open("f_1");
    ops.length = 0;
    file = { 256: ["Amps"] };
    await changed("/decoders/other.toml");
    await changed("/decoders/other.toml", { error: "broken" });
    expect(ops).toEqual([]);
    expect(decoderSignals()).toEqual(["Volts", "Temp"]);
    expect(host.textContent).toBe("");
  });

  it("says why it will not load and keeps the last good one, until it loads again", async () => {
    await open("f_1");
    ops.length = 0;
    await changed(PATH, { error: "expected `]` at line 1" });
    expect(ops).toEqual([]);
    expect(host.textContent).toContain("expected `]` at line 1");
    expect(dashboardSignals()).toEqual(["Volts", "Temp"]);

    file = { 256: ["Amps"] };
    await changed(PATH);
    expect(host.textContent).toBe("");
    expect(dashboardSignals()).toEqual(["Amps"]);
  });

  it("is used but marked when it is of a format this version doesn't know", async () => {
    fileState = { ...LOADS, unsupportedFormat: { kind: "tooNew", format: 99, newest: 1 } };
    await open("f_1");
    expect(host.textContent!.match(/written for a newer WireTAP/g)).toHaveLength(2);

    file = { 256: ["Amps"] };
    await changed(PATH, { unsupportedFormat: { kind: "unreadable" } });
    expect(host.textContent).toContain("format number can't be read");
    expect(decoderSignals()).toEqual(["Amps"]);
    expect(dashboardSignals()).toEqual(["Amps"]);

    await changed(PATH);
    expect(host.textContent).toBe("");
  });

  it("is caught up with after a reconnect, and its error when an app opens on it", async () => {
    fileState = { ...LOADS, error: "expected `]` at line 1" };
    await open("f_1");
    expect(host.textContent).toContain("expected `]` at line 1");

    fileState = LOADS;
    file = { 256: ["Amps"] };
    await act(async () => reconnects.forEach((reconnect) => reconnect()));
    await settle();
    expect(host.textContent).toBe("");
    expect(decoderSignals()).toEqual(["Amps"]);
  });

  it("is loaded once per app and change, with nothing asked that changes it again", async () => {
    await open("f_1");
    ops.length = 0;
    await changed(PATH);
    await settle();
    expect(ops.sort()).toEqual(["catalog.attach", "catalog.attach", "catalog.polls"]);
  });

  it("keeps the Query builder's signal while the file has it", () => {
    const store = useQueryStore.getState();
    store.setCatalog(parsed(JSON.stringify({ 256: ["Volts", "Amps"] })));
    store.setSelectedSignal({ frameId: 256, signalName: "Amps", startBit: 8, bitLength: 8, byteIndex: 1 });

    store.reloadCatalog(parsed(JSON.stringify({ 256: ["Amps", "Volts"] })));
    expect(useQueryStore.getState().selectedSignal).toMatchObject({ signalName: "Amps", startBit: 0, byteIndex: 0 });
    expect(useQueryStore.getState().queryParams.byteIndex).toBe(0);

    store.reloadCatalog(parsed(JSON.stringify({ 256: ["Volts"] })));
    expect(useQueryStore.getState().selectedSignal).toBeNull();
  });
});
