// ui/src/apps/catalog/tree/treeUtils.ts

import type { TomlNode } from "../types";
import type { Protocol } from "../../../types/catalogModel";

/** Stable string key for a node based on its TOML path. */
export function nodeKey(node: TomlNode): string {
  return node.path.join(".");
}

/** Find a node anywhere in a tree by TOML path. */
export function findNodeByPath(nodes: TomlNode[], path: string[]): TomlNode | null {
  const want = path.join(".");
  const stack: TomlNode[] = [...nodes];
  while (stack.length) {
    const n = stack.pop()!;
    if (nodeKey(n) === want) return n;
    if (n.children) stack.push(...n.children);
  }
  return null;
}

const isFrameRoot = (node: TomlNode) => node.type === "section" && nodeKey(node) === "frame";

/** The `["frame", protocol]` sections of the tree. */
export function frameSections(nodes: TomlNode[]): TomlNode[] {
  return nodes.find(isFrameRoot)?.children ?? [];
}

/** The sidebar's top level: the protocols' sections in place of `frame`, or only `protocol`'s. */
export function treeRows(nodes: TomlNode[], protocol: Protocol | null): TomlNode[] {
  return nodes.flatMap((node) =>
    isFrameRoot(node) ? (node.children ?? []).filter((section) => !protocol || section.key === protocol) : [node],
  );
}

export function hasChildRows(node: TomlNode): boolean {
  return !!node.children?.length && node.type !== "meta";
}

/** The keys of every node with child rows. */
export function expandableIds(nodes: TomlNode[]): Set<string> {
  const ids = new Set<string>();
  const walk = (list: TomlNode[]) => {
    for (const node of list.filter(hasChildRows)) {
      ids.add(nodeKey(node));
      walk(node.children!);
    }
  };
  walk(nodes);
  return ids;
}
