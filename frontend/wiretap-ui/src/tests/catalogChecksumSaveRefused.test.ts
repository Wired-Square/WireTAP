// @vitest-environment jsdom
import { describe, it, expect, vi } from "vitest";

const refusal = { field: "byteLength", message: "byte length must be 1 or 2" };
vi.mock("../api/catalog", () => ({
  validateChecksumWs: vi.fn(async () => [refusal]),
  editCatalogOps: vi.fn(async (toml: string) => toml),
}));

import { editCatalogOps } from "../api/catalog";
import { useSignalHandlers } from "../apps/catalog/hooks/handlers/useSignalHandlers";
import { useCatalogForms } from "../apps/catalog/hooks/useCatalogForms";
import { useCatalogEditorStore } from "../stores/catalogEditorStore";
import { renderHookOnce } from "./catalogGoldens";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

describe("a checksum the validator refuses", () => {
  it("opens the validation dialog with its errors and saves nothing", async () => {
    useCatalogEditorStore.getState().openDialog("editChecksum");
    const handlers = renderHookOnce(() => useSignalHandlers(useCatalogForms()));
    const checksum = {
      name: "crc",
      algorithm: "sum8" as const,
      startByte: 7,
      byteLength: 9,
      calcStartByte: 0,
      calcEndByte: 6,
    };

    await handlers.handleSaveChecksum(checksum, ["frame", "can", "0x100"], null);

    const { ui, validation } = useCatalogEditorStore.getState();
    expect(validation.errors).toEqual([refusal]);
    expect(ui.dialogs.validationErrors).toBe(true);
    expect(ui.dialogs.editChecksum).toBe(true);
    expect(editCatalogOps).not.toHaveBeenCalled();
  });
});
