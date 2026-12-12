// @vitest-environment jsdom

import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { describe, it, expect, vi } from "vitest";
import "../i18n";

const validated: unknown[] = [];
vi.mock("../api/catalog", () => ({
  validateChecksumWs: vi.fn(async (input: unknown) => (validated.push(input), [{ field: "checksum.start_byte", message: "past the end" }])),
  editCatalogOps: vi.fn(async (toml: string) => toml),
}));

import { useCatalogForms } from "../apps/catalog/hooks/useCatalogForms";
import { useSignalHandlers } from "../apps/catalog/hooks/handlers/useSignalHandlers";
import { useCatalogEditorStore } from "../stores/catalogEditorStore";
import type { Catalog } from "../types/catalogModel";
import type { ChecksumData } from "../apps/catalog/editorOps";
import { fixtureJson } from "./catalogGoldens";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const pastTheEnd: ChecksumData = { name: "crc", algorithm: "xor", startByte: 20, byteLength: 1, calcStartByte: 0, calcEndByte: 7 };

async function saveChecksum(parentPath: string[]) {
  validated.length = 0;
  let handlers!: ReturnType<typeof useSignalHandlers>;
  function Harness() {
    handlers = useSignalHandlers(useCatalogForms());
    return null;
  }
  await act(async () => createRoot(document.createElement("div")).render(createElement(Harness)));
  await act(async () => handlers.handleSaveChecksum(pastTheEnd, parentPath, null));
  return validated;
}

describe("saving a checksum", () => {
  it("validates its position against the frame's own length", async () => {
    useCatalogEditorStore.setState((s) => ({ tree: { ...s.tree, catalog: fixtureJson<Catalog>("catalog/uds.catalog.json") } }));
    expect(await saveChecksum(["frame", "can", "0x7E0"])).toMatchObject([{ startByte: 20, frameLength: 8 }]);
  });

  it("leaves the length to the validator where no frame holds the checksum", async () => {
    useCatalogEditorStore.setState((s) => ({ tree: { ...s.tree, catalog: fixtureJson<Catalog>("catalog/uds.catalog.json") } }));
    const [input] = (await saveChecksum(["meta", "serial"])) as Record<string, unknown>[];
    expect(input.frameLength).toBeUndefined();
  });
});
