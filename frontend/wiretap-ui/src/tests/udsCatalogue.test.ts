// @vitest-environment jsdom
import { describe, it, expect, vi } from "vitest";
import { framesById } from "../utils/catalogFrames";
import { catalogToTree } from "../apps/catalog/tree/catalogToTree";
import { useDecoderStore } from "../stores/decoderStore";
import type { Catalog } from "../types/catalogModel";
import { fixtureJson } from "./catalogGoldens";

vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async () => () => {}),
  emit: vi.fn(async () => {}),
}));

const uds = () => fixtureJson<Catalog>("catalog/uds.catalog.json");

describe("a catalogue that declares UDS content", () => {
  it("keys only its bus frames by id, so a UDS frame's packed request bytes shadow nothing", () => {
    const byId = framesById(uds());
    expect(byId.get(0x22f190)?.protocol).toBe("can");
    expect(byId.has(0x220100)).toBe(false);
  });

  it("leaves its UDS frames out of the editor's tree", () => {
    const tree = JSON.stringify(catalogToTree(uds()));
    expect(tree).not.toContain("pack_voltage");
    expect(tree).toContain("0x7E0");
  });

  it("opens no Modbus tab in the Decoder for an ISO-TP tunnel", () => {
    useDecoderStore.getState().applyCatalog(uds(), [], "uds.toml");
    expect(useDecoderStore.getState().hasTunnel).toBe(false);
    useDecoderStore.getState().applyCatalog(fixtureJson<Catalog>("catalog/sbrxxx.catalog.json"), [], "sbrxxx.toml");
    expect(useDecoderStore.getState().hasTunnel).toBe(true);
  });
});
