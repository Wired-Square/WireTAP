// ui/src/apps/catalog/tree/catalogToTree.ts
//
// The Catalog Editor's sidebar tree over the served `Catalog`: each node is a
// path into the document (what the edit ops target) and the part of the model
// it shows. Nothing is renamed or re-derived here.

import type { Catalog, Frame, Signal, Mux, FrameChecksum, NodeDef, Protocol } from "../../../types/catalogModel";
import type { TomlNode, TomlNodeType } from "../types";
import i18n from "../../../i18n";

const FRAME_NODE_TYPE: Record<Protocol, TomlNodeType> = {
  can: "can-frame",
  modbus: "modbus-frame",
  serial: "serial-frame",
  uds: "uds-frame",
};

const startBitOf = (n: TomlNode) => n.metadata?.mux?.startBit ?? n.metadata?.signal?.startBit ?? 0;
const byStartBit = (a: TomlNode, b: TomlNode) => startBitOf(a) - startBitOf(b);

/** `prefix` is the path between the frame and `signals`: `[]` or `["mux", …cases]`. */
function signalNode(signal: Signal, index: number, framePath: string[], prefix: string[], inherited: boolean): TomlNode {
  return {
    key: signal.name || i18n.t("catalog:tree.fallback.signal", { number: index + 1 }),
    type: "signal",
    path: [...framePath, ...prefix, "signals", String(index)],
    metadata: { signal, signalIndex: index, inherited: inherited || !!signal.inherited },
  };
}

function muxNode(mux: Mux, framePath: string[], muxPath: string[], inherited: boolean): TomlNode {
  const cases = mux.caseOrder.map((caseValue): TomlNode => {
    const muxCase = mux.cases[caseValue];
    const casePrefix = ["mux", ...muxPath, caseValue];
    const children = muxCase.signals.map((s, i) => signalNode(s, i, framePath, casePrefix, inherited)).sort(byStartBit);
    if (muxCase.mux) children.push(muxNode(muxCase.mux, framePath, [...muxPath, caseValue, "mux"], inherited));
    return {
      key: i18n.t("catalog:tree.fallback.case", { value: caseValue }),
      type: "mux-case",
      path: [...framePath, ...casePrefix],
      children: children.length > 0 ? children : undefined,
      metadata: { muxCase, caseValue, inherited },
    };
  });
  return {
    key: mux.name || i18n.t("catalog:tree.fallback.mux"),
    type: "mux",
    path: [...framePath, "mux", ...muxPath],
    children: cases,
    metadata: { mux, inherited },
  };
}

function checksumNode(checksum: FrameChecksum, index: number, framePath: string[]): TomlNode {
  return {
    key: checksum.name || i18n.t("catalog:tree.fallback.checksum", { number: index + 1 }),
    type: "checksum",
    path: [...framePath, "checksum", String(index)],
    metadata: { checksum, checksumIndex: index },
  };
}

function frameNode(frame: Frame, protocol: Protocol): TomlNode {
  const framePath = ["frame", protocol, frame.key];
  const children: TomlNode[] = [];
  if (frame.mux) children.push(muxNode(frame.mux, framePath, [], !!frame.inheritedFields?.includes("mux")));
  frame.signals.forEach((s, i) => children.push(signalNode(s, i, framePath, [], false)));
  (frame.checksums ?? []).forEach((c, i) => children.push(checksumNode(c, i, framePath)));
  children.sort(byStartBit);
  return {
    key: frame.key,
    type: FRAME_NODE_TYPE[protocol],
    path: framePath,
    children: children.length > 0 ? children : undefined,
    metadata: { frame },
  };
}

function nodeSection(nodes: NodeDef[]): TomlNode {
  return {
    key: "node",
    type: "section",
    path: ["node"],
    children: nodes.map((nodeDef) => ({ key: nodeDef.name, type: "node", path: ["node", nodeDef.name], metadata: { nodeDef } })),
  };
}

const PROTOCOLS: Protocol[] = ["can", "modbus", "serial", "uds"];

/** `meta` first, then `frame` (a section per protocol with frames, UDS frames apart by key) and `node`. */
export function catalogToTree(catalog: Catalog): TomlNode[] {
  const tree: TomlNode[] = [{ key: "meta", type: "meta", path: ["meta"] }];
  const sections = PROTOCOLS.flatMap((protocol): TomlNode[] => {
    const frames = catalog.frames.filter((f) => f.protocol === protocol);
    return frames.length === 0 ? [] : [{ key: protocol, type: "section", path: ["frame", protocol], children: frames.map((f) => frameNode(f, protocol)) }];
  });
  if (sections.length > 0) tree.push({ key: "frame", type: "section", path: ["frame"], children: sections });
  if (catalog.nodes?.length) tree.push(nodeSection(catalog.nodes));
  return tree;
}
