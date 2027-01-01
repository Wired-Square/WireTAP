// ui/src/apps/catalog/hooks/useFrameLayout.ts

import { useEffect, useState } from "react";
import { fieldCells, fieldFromDrag, frameLayout } from "../../../api/catalog";
import { useCatalogEditorStore } from "../../../stores/catalogEditorStore";
import type { BitRange } from "../../../components/BitPreview";
import type { BitLayout, Protocol } from "../../../types/catalogModel";
import { useAsyncAnswer } from "../../../hooks/useAsyncAnswer";
import type { FieldReading } from "../../../generated/FieldReading";
import type { PlacedField } from "../../../generated/PlacedField";
import type { RangeKind } from "../../../generated/RangeKind";
import i18n from "../../../i18n";

const RANGE_FALLBACK_KEYS = {
  selector: "common:bitPreview.muxShort",
  checksum: "common:bitPreview.checksumShort",
  signal: "common:bitPreview.signalShort",
} satisfies Record<RangeKind, string>;

/** The layout around the item at a tree path `["frame", protocol, key, …]`. */
export function useFrameLayout(path: readonly string[] | null): BitLayout | null {
  const content = useCatalogEditorStore((s) => s.content.toml);
  const [layout, setLayout] = useState<BitLayout | null>(null);
  const pathKey = path?.join("\u0000") ?? "";

  useEffect(() => {
    if (!path || path[0] !== "frame" || path.length < 3) {
      setLayout(null);
      return;
    }
    let live = true;
    frameLayout(content, path[1] as Protocol, path[2], path.slice(3))
      .then((next) => live && setLayout(next))
      .catch(() => live && setLayout(null));
    return () => {
      live = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [content, pathKey]);

  return layout;
}

/** BitPreview's ranges; `omitEdited` when the edited item is drawn as the current one. */
export function previewRanges(layout: BitLayout | null, omitEdited = false): BitRange[] {
  return (layout?.ranges ?? [])
    .filter((r) => !(omitEdited && r.edited))
    .map((r) => ({
      name: r.name ?? i18n.t(RANGE_FALLBACK_KEYS[r.kind]),
      start_bit: r.startBit,
      bit_length: r.bitLength,
      type: r.kind === "selector" ? "mux" : "signal",
      cells: r.cells,
    }));
}

const NO_CELLS: number[] = [];

/** The cells of a field being edited, and the field a drag makes; no drag until the layout is known. */
export function useEditedField(
  layout: BitLayout | null,
  { startBit = 0, bitLength = 0 }: { startBit?: number; bitLength?: number },
  byteOrder: FieldReading["byteOrder"] = null,
  format: FieldReading["format"] = null,
): { cells: number[]; fieldFromDrag?: (from: number, to: number) => Promise<PlacedField> } {
  const reading = layout && { byteLength: layout.byteLength, order: layout.order, byteOrder, format };
  const cells = useAsyncAnswer(
    async () => (reading ? fieldCells(reading, startBit, bitLength).catch(() => NO_CELLS) : NO_CELLS),
    [layout, startBit, bitLength, byteOrder, format],
    NO_CELLS,
  );
  return { cells, fieldFromDrag: reading ? (from, to) => fieldFromDrag(reading, from, to) : undefined };
}
