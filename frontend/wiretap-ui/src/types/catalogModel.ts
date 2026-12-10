// src/types/catalogModel.ts
//
// The `wslib-wiretap-catalogue` model as `catalog.parse` serves it, generated from Rust.

import type { Catalog as ServedCatalog } from "../generated/Catalog";
import type { Protocol } from "../generated/Protocol";

/** A catalogue's own protocol: never `uds`, which only a tunnel carries. */
export type CatalogueProtocol = Exclude<Protocol, "uds">;
export type Catalog = Omit<ServedCatalog, "protocol"> & { protocol: CatalogueProtocol };
export type { DisplayHint } from "../generated/DisplayHint";
export type { Endianness } from "../generated/Endianness";
export type { Frame } from "../generated/Frame";
export type { FrameChecksum } from "../generated/FrameChecksum";
export type { FrameLayout } from "../generated/FrameLayout";
export type { Mux } from "../generated/Mux";
export type { MuxCase } from "../generated/MuxCase";
export type { NodeDef } from "../generated/NodeDef";
export type { Protocol } from "../generated/Protocol";
export type { SerialConfig } from "../generated/SerialConfig";
export type { Signal } from "../generated/Signal";
export type { FrameTunnel } from "../generated/FrameTunnel";
export type { UdsTables } from "../generated/UdsTables";
