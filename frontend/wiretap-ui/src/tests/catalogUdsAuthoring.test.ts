// @vitest-environment jsdom
//
// What the editor sends the crate for UDS frames, tunnels and the UDS tables.
// `the_editors_uds_edits_apply_to_the_uds_fixtures` applies these ops to the
// fixture each case names and checks what the catalogue then says.

import { describe, it, vi } from "vitest";

const sent: unknown[] = [];
vi.mock("../api/catalog", () => ({
  editCatalog: vi.fn(async (toml: string, op: unknown) => (sent.push(op), toml)),
  editCatalogOps: vi.fn(async (toml: string, ops: unknown[]) => (sent.push(...ops), toml)),
  validateFrameWs: vi.fn(async () => []),
  validateSignalWs: vi.fn(async () => []),
  catalogParseId: vi.fn(async (text: string) => {
    const t = text.trim();
    return /^0x[0-9a-f]+$/i.test(t) ? parseInt(t, 16) : /^\d+$/.test(t) ? Number(t) : null;
  }),
}));

import { useFrameHandlers } from "../apps/catalog/hooks/handlers/useFrameHandlers";
import { useSignalHandlers } from "../apps/catalog/hooks/handlers/useSignalHandlers";
import { useUdsHandlers } from "../apps/catalog/hooks/handlers/useUdsHandlers";
import { NEW_SIGNAL_FIELDS } from "../apps/catalog/hooks/useCatalogForms";
import { tunnelFormFor, udsEntryFormFor } from "../apps/catalog/udsForms";
import { useCatalogEditorStore } from "../stores/catalogEditorStore";
import type { FrameEditFields } from "../apps/catalog/views/FrameEditView";
import type { UdsFrameConfig } from "../apps/catalog/types";
import type { Catalog } from "../types/catalogModel";
import { expectGolden, fixtureJson, renderHookOnce, type GoldenCase } from "./catalogGoldens";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const FIXTURES = { uds: "catalog/uds.toml", pack: "catalog/uds-pack.toml" } as const;
const served = (name: keyof typeof FIXTURES) => fixtureJson<Catalog>(`catalog/${name === "uds" ? "uds" : "uds-pack"}.catalog.json`);

async function sentBy(call: () => Promise<unknown> | unknown) {
  sent.length = 0;
  await call();
  return [...sent];
}

function setEditor(catalog: Catalog) {
  useCatalogEditorStore.setState((s) => ({
    tree: { ...s.tree, catalog },
    ui: { ...s.ui, dialogs: { ...s.ui.dialogs, validationErrors: false } },
    validation: { ...s.validation, errors: [] },
  }));
}

function frameHandlers(frameFields?: FrameEditFields, editingFrameOriginalKey: string | null = null) {
  const s = { setEditingFrame: vi.fn(), setFrameFields: vi.fn(), setEditingFrameOriginalKey: vi.fn() };
  return { handlers: renderHookOnce(() => useFrameHandlers({ ...s, frameFields, editingFrameOriginalKey })), s };
}

/** The form the editor opens for a frame, as the user leaves it after `edit`. */
function openFrame(catalog: Catalog, key: string, edit: Partial<UdsFrameConfig> = {}) {
  setEditor(catalog);
  const opened = frameHandlers();
  opened.handlers.handleEditFrame({ path: ["frame", "uds", key] });
  const fields = opened.s.setFrameFields.mock.calls[0][0] as FrameEditFields;
  return { ...fields, config: { ...fields.config, ...edit } } as FrameEditFields;
}

const uds = () => useUdsHandlers();

type Case = { name: string; input: { fixture: string } & Record<string, unknown>; run: (input: any) => Promise<unknown> };

const cases: Case[] = [
  {
    name: "Saving every UDS frame unchanged",
    input: { fixture: FIXTURES.pack },
    run: async () => {
      const catalog = served("pack");
      const out = [];
      for (const frame of catalog.frames.filter((f) => f.protocol === "uds")) {
        const fields = openFrame(catalog, frame.key);
        out.push({ fields, ops: await sentBy(() => frameHandlers(fields, frame.key).handlers.handleSaveFrame()) });
      }
      return out;
    },
  },
  {
    name: "Adding a UDS frame: the form the editor starts from, filled in",
    input: {
      fixture: FIXTURES.pack,
      config: { key: "soc", name: "State of charge", node: "BMS", request: "22 01 01", side: "response", sessions: "03", security: "01" },
      length: 1,
      notes: "Percent",
    },
    run: async (p) => {
      setEditor(served("pack"));
      const opened = frameHandlers();
      opened.handlers.handleAddFrame("uds");
      const start = opened.s.setFrameFields.mock.calls[0][0] as FrameEditFields;
      const fields = { ...start, base: { ...start.base, length: p.length, notes: p.notes }, config: { ...start.config, ...p.config } } as FrameEditFields;
      return { start, ops: await sentBy(() => frameHandlers(fields).handlers.handleSaveFrame()) };
    },
  },
  {
    name: "Renaming a UDS frame and moving it to another request",
    input: { fixture: FIXTURES.pack, key: "cell_block_7", edit: { key: "cell_block_8", request: "22 04 08", node: "" } },
    run: async (p) => {
      const fields = openFrame(served("pack"), p.key, p.edit);
      return sentBy(() => frameHandlers(fields, p.key).handlers.handleSaveFrame());
    },
  },
  {
    name: "A signal added to a UDS frame",
    input: { fixture: FIXTURES.pack, key: "pack_voltage" },
    run: async (p) => {
      setEditor(served("pack"));
      const s = {
        setEditingSignal: vi.fn(),
        setSignalFields: vi.fn(),
        setEditingSignalIndex: vi.fn(),
        setCurrentIdForSignal: vi.fn(),
        setCurrentSignalPath: vi.fn(),
      };
      const open = renderHookOnce(() => useSignalHandlers({ ...s, signalFields: NEW_SIGNAL_FIELDS, currentIdForSignal: null, currentSignalPath: [], editingSignalIndex: null }));
      open.handleAddSignal(p.key, ["frame", "uds", p.key]);
      const path = s.setCurrentSignalPath.mock.calls[0][0];
      const save = renderHookOnce(() =>
        useSignalHandlers({ ...s, signalFields: { ...NEW_SIGNAL_FIELDS, name: "PackCurrent", startBit: 16, bitLength: 16 }, currentIdForSignal: p.key, currentSignalPath: path, editingSignalIndex: null }),
      );
      return sentBy(() => save.handleSaveSignal());
    },
  },
  {
    name: "Editing an ISO-TP tunnel: extended addressing, a functional id, raw",
    input: { fixture: FIXTURES.uds, key: "0x7E0", edit: { addressing: "extended", address: "F1", peerAddress: "", functional: "0x7DF", carries: "raw", node: "", notes: "Gateway" } },
    run: async (p) => {
      const catalog = served("uds");
      setEditor(catalog);
      const form = { ...tunnelFormFor(catalog.frames.find((f) => f.key === p.key)?.tunnel), ...p.edit };
      return sentBy(() => renderHookOnce(uds).handleSaveTunnel(p.key, form));
    },
  },
  {
    name: "Adding a tunnel to a frame without one: ISO-TP carrying UDS, then Modbus RTU",
    input: { fixture: FIXTURES.uds, key: "0x100", isoTp: { peer: "0x108", node: "BMS" }, modbusRtu: { protocol: "modbusRtu", deviceAddress: "3", vendorFunctions: "41 42", allowBroadcast: true } },
    run: async (p) => {
      setEditor(served("uds"));
      const fresh = tunnelFormFor(undefined);
      const handlers = renderHookOnce(uds);
      return {
        fresh,
        isoTp: await sentBy(() => handlers.handleSaveTunnel(p.key, { ...fresh, ...p.isoTp })),
        modbusRtu: await sentBy(() => handlers.handleSaveTunnel(p.key, { ...fresh, ...p.modbusRtu })),
      };
    },
  },
  {
    name: "An id the catalogue cannot read is refused before any op",
    input: { fixture: FIXTURES.uds, key: "0x7E0", peer: "seven" },
    run: async (p) => {
      const catalog = served("uds");
      setEditor(catalog);
      const form = { ...tunnelFormFor(catalog.frames.find((f) => f.key === p.key)?.tunnel), peer: p.peer };
      const ops = await sentBy(() => renderHookOnce(uds).handleSaveTunnel(p.key, form));
      return { ops, errors: useCatalogEditorStore.getState().validation.errors };
    },
  },
  {
    name: "Removing a tunnel",
    input: { fixture: FIXTURES.uds, key: "0x7E0" },
    run: (p) => sentBy(() => renderHookOnce(uds).handleRemoveTunnel(p.key)),
  },
  {
    name: "The UDS defaults",
    input: { fixture: FIXTURES.uds, config: { defaultByteOrder: "little", dtcFormat: "j2012" } },
    run: (p) => sentBy(() => renderHookOnce(uds).handleSaveUdsConfig(p.config)),
  },
  {
    name: "UDS table entries: a new file-wide session, a node's level moved to another key, a vendor service's safety, a refusal code removed",
    input: { fixture: FIXTURES.pack },
    run: async () => {
      const catalog = served("pack");
      setEditor(catalog);
      const handlers = renderHookOnce(uds);
      const bms = catalog.nodes!.find((n) => n.name === "BMS")!.uds!;
      const service = catalog.uds!.tables!.services!["186"];
      return {
        forms: [udsEntryFormFor("security", 1, bms.securityLevels!["1"]), udsEntryFormFor("service", 0xba, service)],
        ops: await sentBy(async () => {
          await handlers.handleSaveUdsEntry({ node: null, table: "session", key: null }, { key: "02", name: "Programming", safety: "", notes: "" });
          await handlers.handleSaveUdsEntry({ node: "BMS", table: "security", key: 1 }, { ...udsEntryFormFor("security", 1, bms.securityLevels!["1"]), key: "0x03" });
          await handlers.handleSaveUdsEntry({ node: null, table: "service", key: 0xba }, { ...udsEntryFormFor("service", 0xba, service), safety: "destructive", notes: "Erases the log" });
          await handlers.handleRemoveUdsEntry(null, "nrc", 0x31);
        }),
      };
    },
  },
];

describe("catalogue UDS authoring golden", () => {
  it("matches udsAuthoring.json", async () => {
    const golden: GoldenCase[] = [];
    for (const { name, input, run } of cases) {
      golden.push({ name, input, expected: await run(input) });
    }
    await expectGolden("udsAuthoring.json", golden);
  });
});
