// ui/src/apps/catalog/tree/nodeLabel.ts

import type { TomlNode } from "../types";
import i18n from "../../../i18n";
import { protocolLabel } from "../../../utils/profileTraits";

/** The name a node is shown by: the file's own tables are named in the UI language, the rest by their key. */
export function nodeLabel(node: TomlNode): string {
  const [root, protocol] = node.path;
  if (node.type === "section" && root === "frame" && protocol) {
    return i18n.t("catalog:tree.sections.frames", { protocol: protocolLabel(protocol) });
  }
  return node.path.length === 1 && (root === "meta" || root === "node") ? i18n.t(`catalog:tree.sections.${root}`) : node.key;
}
