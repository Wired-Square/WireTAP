// @vitest-environment jsdom
import { beforeEach, expect, it, vi } from "vitest";

vi.mock("../api/catalog", () => ({
  editCatalog: vi.fn(async (toml: string) => toml),
  editCatalogOps: vi.fn(async (toml: string) => toml),
  validateFrameWs: vi.fn(async () => []),
}));

import { validateFrameWs } from "../api/catalog";
import { useFrameHandlers } from "../apps/catalog/hooks/handlers/useFrameHandlers";
import { createDefaultFrameFields } from "../apps/catalog/views/frameEditUtils";
import { useCatalogEditorStore } from "../stores/catalogEditorStore";
import type { Catalog, Protocol } from "../types/catalogModel";
import { renderHookOnce } from "./catalogGoldens";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const CATALOG = {
  can: { defaultExtended: true },
  frames: [
    { protocol: "can", key: "0x0E0", frameId: 0xe0, isExtended: true, inheritedFields: ["extended"] },
    { protocol: "can", key: "0x100", frameId: 0x100, isExtended: false },
    { protocol: "modbus", key: "5000", frameId: 5000 },
  ],
} as unknown as Catalog;

async function saved(protocol: Protocol, key: string) {
  const fields = createDefaultFrameFields(protocol);
  if (fields.config.protocol === "can") fields.config.id = key;
  else fields.modbusFrameKey = key;
  const handlers = renderHookOnce(() => useFrameHandlers({ frameFields: fields, setEditingFrame: vi.fn() }));
  await handlers.handleSaveFrame();
  return vi.mocked(validateFrameWs).mock.calls[0][0];
}

beforeEach(() => {
  vi.mocked(validateFrameWs).mockClear();
  useCatalogEditorStore.setState((s) => ({ tree: { ...s.tree, catalog: CATALOG } }));
});

it("a CAN frame is checked against the others by the `extended` each one sets", async () => {
  const sent = await saved("can", "224");
  expect(sent.defaultExtended).toBe(true);
  expect(sent.existingFrames).toEqual([{ key: "0x0E0", extended: undefined }, { key: "0x100", extended: false }]);
  expect(sent.existingKeys).toEqual(["0x0E0", "0x100"]);
});

it("a Modbus register sends no CAN frames", async () => {
  expect((await saved("modbus", "5001")).existingFrames).toBeUndefined();
});

it("a refused frame says why", async () => {
  const refusal = { field: "id", message: "CAN frame with ID 224 already exists as 0x0E0" };
  vi.mocked(validateFrameWs).mockResolvedValueOnce([refusal]);
  useCatalogEditorStore.getState().closeDialog("validationErrors");
  await saved("can", "224");
  const { ui, validation } = useCatalogEditorStore.getState();
  expect(validation.errors).toEqual([refusal]);
  expect(ui.dialogs.validationErrors).toBe(true);
});
