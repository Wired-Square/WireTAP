// ui/src/apps/catalog/tree/searchTree.ts

import { NAME_KEYED_FRAME_ID } from "../../../generated/wireConstants";
import { byteToHex } from "../../../utils/byteUtils";
import { formatFrameId } from "../../../utils/frameIds";
import type { TomlNode } from "../types";
import { nodeKey } from "./treeUtils";

const EXACT_NUMBER = 0;
const DEVICE_ADDRESS = 1;
const PART = 2;

interface NumberQuery {
  digits: string;
  prefixed: boolean;
  decimal: boolean;
  values: number[];
}

interface Query {
  text: string;
  number: NumberQuery | null;
  /** The hex digits of a byte string typed with or without spaces. */
  bytes: string | null;
}

function parseNumber(query: string): NumberQuery | null {
  const match = /^(0x)?([0-9a-f]+)$/i.exec(query);
  if (!match) return null;
  const digits = match[2].toUpperCase();
  const prefixed = !!match[1];
  const decimal = !prefixed && /^\d+$/.test(digits);
  const values = [parseInt(digits, 16)];
  if (decimal) values.push(parseInt(digits, 10));
  return { digits, prefixed, decimal, values };
}

function parseQuery(query: string): Query {
  const trimmed = query.trim();
  const bytes = /^(?:0x)?([0-9a-f\s]+)$/i.exec(trimmed);
  return {
    text: trimmed.toLowerCase(),
    number: parseNumber(trimmed),
    bytes: bytes && bytes[1].replace(/\s/g, "").toUpperCase(),
  };
}

function rankId(number: NumberQuery, id: number, span: number, isExtended?: boolean | null): number | null {
  if (number.values.some((v) => v >= id && v < id + span)) return EXACT_NUMBER;
  const hex = formatFrameId(id, "hex", isExtended).slice(2);
  const { digits, prefixed, decimal } = number;
  const inHex = prefixed ? hex.startsWith(digits) || hex.replace(/^0+/, "").startsWith(digits) : hex.includes(digits);
  return inHex || (decimal && String(id).includes(digits)) ? PART : null;
}

function rankRequest(digits: string, request: readonly number[]): number | null {
  const bytes = request.map(byteToHex);
  if (bytes.join("") === digits) return EXACT_NUMBER;
  return bytes.some((_, i) => bytes.slice(i).join("").startsWith(digits)) ? PART : null;
}

function ranksOf(node: TomlNode, { text, number, bytes }: Query): (number | null)[] {
  const { frame, signal, nodeDef } = node.metadata ?? {};
  const named = [node.key, frame?.name, frame?.transmitter].some((name) => name?.toLowerCase().includes(text));
  const ranks: (number | null)[] = [named ? PART : null];

  if (frame?.udsRequest && bytes) ranks.push(rankRequest(bytes, frame.udsRequest));
  if (!number) return ranks;

  if (frame && frame.protocol !== "uds" && frame.frameId !== NAME_KEYED_FRAME_ID) {
    ranks.push(rankId(number, frame.frameId, frame.modbusRegisterCount ?? 1, frame.isExtended));
  }
  if (signal?.modbusRegister != null) {
    ranks.push(rankId(number, signal.modbusRegister, signal.modbusRegisterCount ?? 1));
  }
  const address = frame?.modbusDeviceAddress ?? nodeDef?.deviceAddress;
  if (address != null && number.values.includes(address)) ranks.push(DEVICE_ADDRESS);
  return ranks;
}

/**
 * The paths of the rows `query` finds, in stepping order: the numbers it names
 * exactly, device addresses, then names and part matches, each in tree order.
 * Headings are never found.
 */
export function searchTree(nodes: TomlNode[], query: string): string[][] {
  const parsed = parseQuery(query);
  if (!parsed.text) return [];
  const found: { path: string[]; rank: number }[] = [];
  const walk = (list: TomlNode[]) => {
    for (const node of list) {
      if (node.type !== "section" && node.type !== "meta") {
        const ranks = ranksOf(node, parsed).filter((rank) => rank !== null);
        if (ranks.length > 0) found.push({ path: node.path, rank: Math.min(...ranks) });
      }
      walk(node.children ?? []);
    }
  };
  walk(nodes);
  return found.sort((a, b) => a.rank - b.rank).map(({ path }) => path);
}

/** The tree cut down to the nodes at `paths` and their ancestors. */
export function narrowTree(nodes: TomlNode[], paths: string[][]): TomlNode[] {
  const wanted = new Set(paths.map((path) => path.join(".")));
  const narrow = (list: TomlNode[]): TomlNode[] =>
    list.flatMap((node): TomlNode[] => {
      const children = narrow(node.children ?? []);
      if (children.length > 0) return [{ ...node, children }];
      return wanted.has(nodeKey(node)) ? [{ ...node, children: undefined }] : [];
    });
  return narrow(nodes);
}
