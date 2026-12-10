// ui/src/apps/catalog/model.ts
//
// Lookups into the served `Catalog` by the editor's tree paths. A frame is
// identified by its protocol and key, never its bare id.

import type { Catalog, Endianness, Frame, Protocol } from "../../types/catalogModel";
import { frameByKey } from "../../utils/catalogFrames";

/** The frame a path `["frame", protocol, key, …]` lies in. */
export function frameAt(catalog: Catalog | null, path: readonly string[]): Frame | undefined {
  const [section, protocol, key] = path;
  return section === "frame" ? frameByKey(catalog, protocol as Protocol, key) : undefined;
}

export function hasFrames(catalog: Catalog | null, protocol: Protocol): boolean {
  return catalog?.frames.some((f) => f.protocol === protocol) ?? false;
}

/** Whether the catalogue speaks UDS anywhere: its tables, a UDS frame or a tunnel carrying it. */
export function usesUds(catalog: Catalog | null): boolean {
  return !!catalog?.uds || !!catalog?.nodes?.some((n) => n.uds) || !!catalog?.frames.some((f) => f.protocol === "uds" || f.tunnel?.carries === "uds");
}

/** The byte order a signal of `protocol` decodes with when it states none. */
export function defaultByteOrder(catalog: Catalog | null, protocol: string): Endianness | undefined {
  const defaults = catalog?.effectiveDefaults;
  if (!defaults) return undefined;
  switch (protocol) {
    case "can":
      return defaults.canByteOrder;
    case "serial":
      return defaults.serialByteOrder;
    case "uds":
      return defaults.udsByteOrder;
    default:
      return defaults.modbusByteOrder;
  }
}
