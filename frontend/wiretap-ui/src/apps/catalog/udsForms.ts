// ui/src/apps/catalog/udsForms.ts
//
// The tunnel and UDS entry forms: what the user typed, to the field sets the
// crate's ops take. Ids are read by the catalogue's own parse; bytes are hex.

import i18n from "../../i18n";
import { catalogParseId } from "../../api/catalog";
import { byteToHex, hexToBytes, spacedHex } from "../../utils/byteUtils";
import { formatFrameId } from "../../utils/frameIds";
import type { Catalog, FrameTunnel, UdsTables } from "../../types/catalogModel";
import type { UdsEntryTarget } from "../../stores/catalogEditorStore";
import type { UdsService } from "../../generated/UdsService";
import type { TunnelFields, UdsEntryFields, UdsTableName } from "../../types/catalogEdit";
import type { IsoTpTunnelAddressing } from "../../generated/IsoTpTunnelAddressing";
import type { IsoTpTunnelPayload } from "../../generated/IsoTpTunnelPayload";
import type { TunnelProtocol } from "../../generated/TunnelProtocol";
import type { UdsSafety } from "../../generated/UdsSafety";

export interface TunnelForm {
  protocol: TunnelProtocol;
  peer: string;
  carries: IsoTpTunnelPayload;
  node: string;
  addressing: IsoTpTunnelAddressing;
  address: string;
  peerAddress: string;
  functional: string;
  deviceAddress: string;
  vendorFunctions: string;
  allowBroadcast: boolean;
  notes: string;
}

const byteText = (n?: number | null) => (n == null ? "" : byteToHex(n));
const idText = (n?: number | null) => (n == null ? "" : formatFrameId(n));
const lines = (text: string) => (text ? text.split("\n") : []);

export function tunnelFormFor(tunnel?: FrameTunnel | null): TunnelForm {
  return {
    protocol: tunnel?.protocol ?? "isoTp",
    peer: idText(tunnel?.peer),
    carries: tunnel?.carries ?? (tunnel ? "raw" : "uds"),
    node: tunnel?.node ?? "",
    addressing: tunnel?.addressing ?? "normal",
    address: byteText(tunnel?.address),
    peerAddress: byteText(tunnel?.peerAddress),
    functional: idText(tunnel?.functional),
    deviceAddress: tunnel?.deviceAddress == null ? "" : String(tunnel.deviceAddress),
    vendorFunctions: spacedHex(tunnel?.vendorFunctions ?? []),
    allowBroadcast: tunnel?.allowBroadcast ?? false,
    notes: (tunnel?.notes ?? []).join("\n"),
  };
}

/** A blank id is none; one the catalogue cannot read is refused. */
async function parsedId(text: string): Promise<number | undefined> {
  if (!text.trim()) return undefined;
  const id = await catalogParseId(text);
  if (id === null) throw new Error(i18n.t("catalog:tunnel.badId", { text: text.trim() }));
  return id;
}

const firstByte = (text: string) => hexToBytes(text)[0];

/** The crate drops what the tunnel's protocol does not use. */
export async function tunnelFieldsOf(form: TunnelForm): Promise<TunnelFields> {
  return {
    protocol: form.protocol,
    peer: await parsedId(form.peer),
    carries: form.carries,
    node: form.node || undefined,
    addressing: form.addressing,
    address: firstByte(form.address),
    peerAddress: firstByte(form.peerAddress),
    functional: await parsedId(form.functional),
    deviceAddress: await parsedId(form.deviceAddress),
    vendorFunctions: hexToBytes(form.vendorFunctions),
    allowBroadcast: form.allowBroadcast,
    notes: lines(form.notes),
  };
}

/** Each `uds` table by the name the edit op takes, to its field in the served tables. */
export const UDS_TABLE_FIELDS: Record<UdsTableName, keyof UdsTables> = {
  session: "sessions",
  security: "securityLevels",
  dtc: "dtcs",
  service: "services",
  nrc: "nrcs",
};

/** The entry a target names, as the catalogue serves it. */
export function udsEntryAt(catalog: Catalog | null, { node, table, key }: UdsEntryTarget): UdsService | undefined {
  if (key === null) return undefined;
  const tables = node === null ? catalog?.uds?.tables : catalog?.nodes?.find((n) => n.name === node)?.uds;
  return tables?.[UDS_TABLE_FIELDS[table]]?.[String(key)];
}

/** A key as the file writes it: three bytes for a DTC, else one. */
export function udsKeyText(table: UdsTableName, key: number): string {
  return `0x${key.toString(16).toUpperCase().padStart(table === "dtc" ? 6 : 2, "0")}`;
}

/** Hex as UDS writes it, `0x` or not: `10` is 0x10. Null when blank. */
export function udsKeyOf(text: string): number | null {
  const bytes = hexToBytes(text);
  return bytes.length === 0 ? null : bytes.reduce((n, b) => n * 256 + b, 0);
}

export interface UdsEntryForm {
  key: string;
  name: string;
  safety: UdsSafety | "";
  notes: string;
}

export function udsEntryFormFor(
  table: UdsTableName,
  key: number | null,
  entry?: { name?: string | null; safety?: UdsSafety | null; notes?: string[] },
): UdsEntryForm {
  return {
    key: key === null ? "" : udsKeyText(table, key),
    name: entry?.name ?? "",
    safety: entry?.safety ?? "",
    notes: (entry?.notes ?? []).join("\n"),
  };
}

export function udsEntryFieldsOf(form: UdsEntryForm): UdsEntryFields {
  return { name: form.name, safety: form.safety || undefined, notes: lines(form.notes) };
}
