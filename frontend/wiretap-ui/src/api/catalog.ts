// ui/src/api/catalog.ts
// Catalog-related Tauri commands

import { invoke } from "@tauri-apps/api/core";
import { wsTransport } from "../services/wsTransport";
import type { BitLayout, Catalog, Protocol } from "../types/catalogModel";
import type { EditOp } from "../types/catalogEdit";
// Type-only: erased at build time, so the catalogue picker gets this field without
// the sharing store's runtime subtree landing in every panel that mounts it.
import type { CatalogSyncStatus } from "./catalogShare";
import type { DiffLine } from "../generated/DiffLine";
import type { ChecksumInput } from "../generated/ChecksumInput";
import type { FieldReading } from "../generated/FieldReading";
import type { PlacedField } from "../generated/PlacedField";
import type { SignalInput } from "../generated/SignalInput";
import type { CatalogFileState } from "../generated/CatalogFileState";
import type { CatalogFindings } from "../generated/CatalogFindings";
import type { UnsupportedFormat } from "../generated/UnsupportedFormat";

export type { DiffLine };

export interface CatalogMetadata {
  name: string;
  filename: string;
  path: string;
  /**
   * How this catalogue stands across every repository tracking it. Folded in Rust,
   * so a picker mounted by five panels draws it without the sharing store.
   */
  syncStatus: CatalogSyncStatus;
  /** How many repositories track it — `0` exactly when `syncStatus` is `localOnly`. */
  trackedRepoCount: number;
}

/**
 * Open a catalog file at the given path
 */
export async function openCatalog(path: string): Promise<string> {
  return await invoke<string>("open_catalog", { path });
}

/**
 * Save catalog content to a file
 */
export async function saveCatalog(path: string, content: string): Promise<void> {
  await invoke("save_catalog", { path, content });
}

/**
 * Validation error from the backend
 */
export interface ValidationError {
  field: string;
  message: string;
}

/**
 * Validation result from the backend
 */
export interface ValidationResult {
  valid: boolean;
  errors: ValidationError[];
}

// ── Canonical catalogue API over the binary WebSocket (wslib-wiretap-catalogue crate) ──
// These route to the `catalog.*` command surface in crates/wiretap-app (dispatch_catalog_command);
// the live decode they enable is pushed as DecodedSignals.

/**
 * Parse any-protocol catalogue TOML into the resolved {@link Catalog} model
 * (CAN/Serial/Modbus; shorthands + mirror/copy inheritance resolved in Rust).
 */
export async function parseCatalog(content: string): Promise<Catalog> {
  return await wsTransport.command<Catalog>("catalog.parse", { content });
}

export async function parseCatalogAtPath(path: string): Promise<Catalog> {
  return parseCatalog(await openCatalog(path));
}

/** What a bit-layout preview of the item at `path` below the frame shows; null when there is none. */
export async function frameLayout(content: string, protocol: Protocol, key: string, path: string[]): Promise<BitLayout | null> {
  return await wsTransport.command<BitLayout | null>("catalog.frameLayout", { content, protocol, key, path });
}

/** The cells the decoder reads a field from. */
export async function fieldCells(reading: FieldReading, startBit: number, bitLength: number): Promise<number[]> {
  return await wsTransport.command<number[]>("catalog.fieldCells", { reading, startBit, bitLength });
}

/** The field a drag between two cells makes. */
export async function fieldFromDrag(reading: FieldReading, from: number, to: number): Promise<PlacedField> {
  return await wsTransport.command<PlacedField>("catalog.fieldFromDrag", { reading, from, to });
}

/** A frame key's numeric id as the catalogue reads it, null for a name. */
export async function catalogParseId(id: string): Promise<number | null> {
  return await wsTransport.command<number | null>("catalog.parseId", { id });
}

/** Whether the catalogue file loads, and is of a format this version knows. */
export async function catalogFileState(path: string): Promise<CatalogFileState> {
  return await wsTransport.command<CatalogFileState>("catalog.fileState", { path });
}

/** Validate catalogue TOML, returning field-path + message findings and notes. */
export async function validateCatalogWs(content: string): Promise<CatalogFindings> {
  return await wsTransport.command<CatalogFindings>("catalog.validate", { content });
}

// ── Granular, save-time form validation (single source of truth in the crate) ──
// Each returns the findings array (empty = valid); the edit handlers block save
// when non-empty, exactly as the former TS validators did.

/** Validate `[meta]` fields. `meta` = `{ name, version }`. */
export async function validateMetaWs(meta: { name: string; version: number }): Promise<ValidationError[]> {
  return (await wsTransport.command<ValidationResult>("catalog.validateMeta", meta)).errors;
}

/** Validate a frame's identity + common + protocol-config fields. */
export interface FrameValidationInput {
  protocol: "can" | "modbus" | "serial";
  /** CAN id, serial frame_id, or the Modbus table key. */
  key: string;
  length?: number;
  transmitter?: string;
  interval?: number;
  maxLength?: number;
  extended?: boolean;
  /** The catalogue's own default, for a frame that does not set `extended`. */
  defaultExtended?: boolean;
  registerNumber?: number | null;
  deviceAddress?: number | null;
  /** The device (slave) address a register is read from (matched to a node). */
  nodeAddress?: number;
  registerType?: string;
  registerBase?: number;
  existingKeys?: string[];
  /** The CAN frames, each with the `extended` the file sets, not the resolved kind. */
  existingFrames?: { key: string; extended?: boolean }[];
  originalKey?: string;
  availablePeers?: string[];
}
export async function validateFrameWs(input: FrameValidationInput): Promise<ValidationError[]> {
  return (await wsTransport.command<ValidationResult>("catalog.validateFrame", input)).errors;
}

export async function validateSignalWs(signal: SignalInput): Promise<ValidationError[]> {
  return (await wsTransport.command<ValidationResult>("catalog.validateSignal", signal)).errors;
}

export async function validateChecksumWs(checksum: ChecksumInput): Promise<ValidationError[]> {
  return (await wsTransport.command<ValidationResult>("catalog.validateChecksum", checksum)).errors;
}

/**
 * Apply one comment-/formatting-preserving edit in Rust (the `wslib-wiretap-catalogue`
 * crate, via `toml_edit`) and return the new TOML. `op` is an `EditOp` payload
 * (see editorOps.ts); only the targeted entry changes, comments survive.
 */
export async function editCatalog(content: string, op: EditOp): Promise<string> {
  return await wsTransport.command<string>("catalog.edit", { content, ...op });
}

/** Apply typed edit ops in one pass, all or nothing, and return the new TOML. */
export async function editCatalogOps(content: string, ops: EditOp[]): Promise<string> {
  return await wsTransport.command<string>("catalog.edits", { content, ops });
}

/** Result of {@link diffCatalog}: a dirty flag plus the unified line diff. */
export interface CatalogDiff {
  dirty: boolean;
  lines: DiffLine[];
}

/**
 * Diff the working buffer against the last-saved baseline in Rust. Drives both
 * the unsaved-changes indicator and the Text-mode diff view from one source.
 */
export async function diffCatalog(current: string, baseline: string): Promise<CatalogDiff> {
  return await wsTransport.command<CatalogDiff>("catalog.diff", { current, baseline });
}

/** Result of {@link migrateCatalog}: whether the text was upgraded, the upgraded
 * TOML (equal to the input when unchanged), and a human-readable summary. */
export interface CatalogMigration {
  changed: boolean;
  toml: string;
  summary: string[];
  /** The text is of a format this version doesn't know, and is given back as it was. */
  unsupportedFormat?: UnsupportedFormat;
}

/**
 * Upgrade a catalogue's text to the current schema in Rust (comment-preserving).
 * The editor loads the result as the working buffer while keeping the on-disk
 * text as the diff baseline, so a previously silent in-memory migration surfaces
 * as a real, saveable diff.
 */
export async function migrateCatalog(content: string): Promise<CatalogMigration> {
  return await wsTransport.command<CatalogMigration>("catalog.migrate", { content });
}

/** A Modbus poll group sent to the Rust reader as JSON (mirrors the backend
 *  `PollGroup`). Built in Rust from the catalogue's `[frame.modbus.*]` entries. */
export interface ModbusPollGroup {
  register_type: "holding" | "input" | "coil" | "discrete";
  /** Protocol-level start address (0-based, 0-65535). */
  start_register: number;
  /** Number of registers (or coils) to read. */
  count: number;
  /** Poll interval in milliseconds. */
  interval_ms: number;
  /** frame_id to emit (= catalog register_number). */
  frame_id: number;
  /** Device (slave) address to poll — resolved from the register's slave node. */
  device_address: number;
  /**
   * How the response becomes frames. Catalogue polls are always `block` (their
   * signals are bit offsets into the whole block); range-derived discovery polls
   * default to `per_register` so change analysis works per register.
   */
  emit_mode?: "block" | "per_register";
  /** Built from a catalogue rather than a register range. */
  from_catalogue?: boolean;
}

/**
 * Build Modbus poll groups from catalogue TOML in Rust (the single source of
 * truth for the catalogue → polls mapping, shared with the MCP/headless open
 * flow). Empty for a non-Modbus catalogue.
 */
export async function catalogPolls(content: string): Promise<ModbusPollGroup[]> {
  return await wsTransport.command<ModbusPollGroup[]>("catalog.polls", { content });
}

/**
 * Attach a catalogue to a session so the backend decodes its frames in Rust and
 * streams them as `DecodedSignals` (consumed by Decoder/Dashboard/Modbus). Returns
 * the number of frames bound. `path`, when given, is recorded as the session's
 * authoritative decoder path and surfaced back via `ActiveSessionInfo.catalogPath`.
 * `subscriber` alone receives the `DecodedBacklog` of what was already delivered.
 */
export async function attachCatalog(
  sessionId: string,
  content: string,
  path: string | undefined,
  subscriber: string,
): Promise<{ attached: boolean; frames: number; catalog: Catalog }> {
  return await wsTransport.command("catalog.attach", { session_id: sessionId, content, path, subscriber });
}

/** Import a DBC file to catalogue TOML via the crate (over the WebSocket). */
export async function importDbcWs(content: string): Promise<string> {
  return await wsTransport.command<string>("catalog.import_dbc", { content });
}

/** Export catalogue TOML to DBC text via the crate (over the WebSocket). */
export async function exportDbcWs(
  content: string,
  receiver = "WireTAP",
  muxMode: DbcMuxMode = "extended",
): Promise<string> {
  return await wsTransport.command<string>("catalog.export_dbc", { content, receiver, muxMode });
}

/**
 * List all catalogs in the decoder directory.
 *
 * The directory is resolved in Rust (from settings), so callers must NOT gate
 * this on having a decoder dir — it works before settings resolve. Gating on it
 * left the catalog list empty when settings loaded late at startup.
 */
export async function listCatalogs(): Promise<CatalogMetadata[]> {
  return await invoke<CatalogMetadata[]>("list_catalogs");
}

/**
 * Write an outside catalogue into the decoder directory, returning its new path.
 *
 * Rust owns the naming: `filename` is sanitised and, if it is taken, given the
 * next free `-N` suffix rather than overwriting.
 */
export async function importCatalog(filename: string, content: string): Promise<string> {
  return await invoke<string>("import_catalog", { filename, content });
}

/** The filename a new catalogue named `name` is first offered under. */
export async function newCatalogFilename(name: string, hexIds: boolean): Promise<string> {
  return await invoke<string>("new_catalog_filename", { name, hexIds });
}

/**
 * Duplicate a catalog with a new name
 */
export async function duplicateCatalog(sourcePath: string, newName: string, newFilename: string): Promise<void> {
  await invoke("duplicate_catalog", {
    sourcePath,
    newName,
    newFilename,
  });
}

/**
 * Rename a catalog
 */
export async function renameCatalog(oldPath: string, newName: string, newFilename: string): Promise<void> {
  await invoke("rename_catalog", {
    oldPath,
    newName,
    newFilename,
  });
}

/**
 * Delete a catalog file
 */
export async function deleteCatalog(path: string): Promise<void> {
  await invoke("delete_catalog", { path });
}

/**
 * Write raw bytes to a file (used for image export)
 */
export async function saveBinaryFile(path: string, data: number[]): Promise<void> {
  await invoke("save_binary_file", { path, data });
}

/**
 * DBC multiplexing export mode
 * - "extended": Uses SG_MUL_VAL_ with proper mNM notation for nested mux (default)
 * - "flattened": Legacy mode that flattens nested mux into composite values
 */
export type DbcMuxMode = "extended" | "flattened";

