// @vitest-environment jsdom
import { readFileSync } from "node:fs";
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import "../i18n";
import DecoderUdsView from "../apps/decoder/views/DecoderUdsView";
import { resolve } from "node:path";
import { describe, it, expect, vi } from "vitest";
import { framesById } from "../utils/catalogFrames";
import { catalogToTree } from "../apps/catalog/tree/catalogToTree";
import { buildFrameGroups, UNASSIGNED } from "../apps/catalog/tree/frameGroups";
import { getDecodedFrames, getUdsFrames, getUdsMessages, useDecoderStore } from "../stores/decoderStore";
import type { DecodedSignalsEntry } from "../services/wsProtocol";
import type { Catalog } from "../types/catalogModel";
import { fixtureJson } from "./catalogGoldens";

vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async () => () => {}),
  emit: vi.fn(async () => {}),
}));

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const uds = () => fixtureJson<Catalog>("catalog/uds.catalog.json");

const golden = readFileSync(resolve(__dirname, "../../../../crates/wiretap-app/src/ws/decoded-golden.jsonl"), "utf-8");
const udsBatch = () => JSON.parse(golden.trim().split("\n")[4]) as DecodedSignalsEntry[];

describe("a catalogue that declares UDS content", () => {
  it("keys only its bus frames by id, so a UDS frame's packed request bytes shadow nothing", () => {
    const byId = framesById(uds());
    expect(byId.get(0x22f190)?.protocol).toBe("can");
    expect(byId.has(0x220100)).toBe(false);
  });

  it("gives its UDS frames their own group in the editor's tree, by key, apart from the CAN frame sharing a number", () => {
    const sections = catalogToTree(uds()).find((n) => n.key === "frame")!.children!;
    const group = (protocol: string) => sections.find((s) => s.key === protocol)!.children!.map((f) => [f.type, f.path.join(".")]);
    expect(group("can")).toEqual([
      ["can-frame", "frame.can.0x100"],
      ["can-frame", "frame.can.0x22F190"],
      ["can-frame", "frame.can.0x7E0"],
    ]);
    expect(group("uds")).toEqual([
      ["uds-frame", "frame.uds.pack_voltage"],
      ["uds-frame", "frame.uds.vin"],
    ]);
  });

  it("lists a UDS frame under its ECU in the Nodes view", () => {
    const groups = buildFrameGroups(catalogToTree(uds()), "nodes").map((g) => [g.label, g.frames.map((f) => f.key)]);
    expect(groups).toEqual([
      ["BMS", ["vin"]],
      [UNASSIGNED, ["0x100", "0x7E0", "pack_voltage", "0x22F190"]],
    ]);
  });

  it("opens the UDS tab, not the Modbus one, in the Decoder for an ISO-TP tunnel", () => {
    useDecoderStore.getState().applyCatalog(uds(), [], "uds.toml");
    expect(useDecoderStore.getState()).toMatchObject({ hasTunnel: false, hasUdsTunnel: true });
    useDecoderStore.getState().applyCatalog(fixtureJson<Catalog>("catalog/sbrxxx.catalog.json"), [], "sbrxxx.toml");
    expect(useDecoderStore.getState()).toMatchObject({ hasTunnel: true, hasUdsTunnel: false });
  });

  it("keeps the UDS frames Rust decoded apart from a bus frame sharing their number", () => {
    const [first, ...rest] = udsBatch();
    const busFrame = { ...first, frameId: 0x22f190, maskedFrameId: 0x22f190, isExtended: true, uds: undefined,
      signals: [{ display: "7", format: null, muxValue: null, name: "Bus_Value", scaled: 7, unit: null, value: 7 }] };
    const store = useDecoderStore.getState();
    store.applyCatalog(uds(), [], "uds.toml");
    store.clearDecoded();
    store.applyDecodedBatch([busFrame, first, ...rest]);

    expect(getDecodedFrames().peek(0x22f190)?.signals.map((s) => s.name)).toEqual(["Bus_Value"]);
    expect(getDecodedFrames().peek(0x7e8)).toBeUndefined();
    expect(getUdsMessages()).toHaveLength(3);
    expect([...getUdsFrames().keys()]).toEqual(["vin", "pack_voltage"]);
    expect(getUdsFrames().get("vin")?.signals.map((s) => [s.name, s.value])).toEqual([["VIN", "5YJ3E1EA7KF000001"]]);
  });

  it("shows each UDS frame's values and every exchange, newest first, in the Decoder's UDS tab", () => {
    const store = useDecoderStore.getState();
    store.applyCatalog(uds(), [], "uds.toml");
    store.clearDecoded();
    store.applyDecodedBatch(udsBatch());
    const host = document.createElement("div");
    const root = createRoot(host);
    act(() => root.render(createElement(DecoderUdsView, {
      messages: getUdsMessages(), frames: getUdsFrames(), displayFrameIdFormat: "hex", useLocalTimezone: false,
    })));

    const rows = [...host.querySelectorAll("tbody tr")].map((tr) => tr.textContent);
    expect(rows[0]).toContain("VIN5YJ3E1EA7KF000001");
    expect(rows[1]).toContain("PackVoltage400");
    expect(rows[2]).toContain("Negative: requestOutOfRange (0x31)");
    expect(rows[2]).toContain("0x7E0 → 0x7E8");
    expect(rows[3]).toContain("VIN 5YJ3E1EA7KF000001, PackVoltage 400");
    expect(rows[4]).toContain("ReadDataByIdentifier DID 0xF190");
    expect(rows[4]).toContain("Positive");
    act(() => root.unmount());
  });
});
