// ui/src/apps/catalog/tree/renderTreeNode.tsx

import React from "react";
import {
  ChevronDown, ChevronRight, Link2, Layers,
  Zap, Lock, ClipboardList, User, Shuffle, MapPin,
  type Glyph,
} from "../../../components/icons";
import { iconMd, iconSm } from "../../../styles/spacing";
import i18n from "../../../i18n";
import { hoverLight } from "../../../styles";
import { textMuted, textSecondary } from "../../../styles/colourTokens";
import { formatFrameId as formatId } from "../../../utils/frameIds";
import { spacedHex } from "../../../utils/byteUtils";
import { NAME_KEYED_FRAME_ID } from "../../../generated/wireConstants";
import type { Frame } from "../../../types/catalogModel";
import type { TomlNode } from "../types";
import { nodeLabel } from "./nodeLabel";
import { hasChildRows } from "./treeUtils";
import { IconButton } from "../../../components/Button";
import { Badge } from "../../../components/Badge";
import { MODBUS_REGISTER_TONES, protocolTone } from "../../../utils/profileTraits";

export type RenderTreeNode = (node: TomlNode, depth?: number) => React.ReactNode;

export type CreateRenderTreeNodeArgs = {
  expandedNodes: Set<string>;
  selectedNode: TomlNode | null;
  onNodeClick: (node: TomlNode) => void;
  onToggleExpand: (node: TomlNode) => void;
  displayFrameIdFormat?: "hex" | "decimal";
};

/** Icon per node type. A frame has its id badge instead. */
const NODE_ICON: Record<string, { Icon: Glyph; cls: string }> = {
  signal:          { Icon: Zap,           cls: "text-amber" },
  checksum:        { Icon: Lock,          cls: textMuted },
  meta:            { Icon: ClipboardList, cls: textMuted },
  node:            { Icon: User,          cls: textMuted },
  mux:             { Icon: Shuffle,       cls: "text-blue" },
  "mux-case":      { Icon: MapPin,        cls: textMuted },
};

/**
 * Creates a stable `renderTreeNode` function that can be passed into CatalogTreePanel.
 *
 * Note: selection/expansion state lives in CatalogEditor; this is purely presentational.
 */
export function createRenderTreeNode({
  expandedNodes,
  selectedNode,
  onNodeClick,
  onToggleExpand,
  displayFrameIdFormat = "hex",
}: CreateRenderTreeNodeArgs): RenderTreeNode {
  const idText = (frame: Frame) => {
    if (frame.protocol === "uds") return frame.udsRequest && spacedHex(frame.udsRequest);
    return frame.frameId === NAME_KEYED_FRAME_ID ? null : formatId(frame.frameId, displayFrameIdFormat, frame.isExtended);
  };

  const render: RenderTreeNode = (node, depth = 0) => {
    const nodePath = node.path.join(".");
    const isExpanded = expandedNodes.has(nodePath);
    const hasChildren = hasChildRows(node);
    const isSelected = (selectedNode?.path.join(".") ?? "") === nodePath;
    const { frame, signal, mux, muxCase, checksum, nodeDef } = node.metadata ?? {};
    const notes = (frame ?? signal ?? mux ?? muxCase ?? checksum ?? nodeDef)?.notes;
    const note = (max: number) => {
      const first = notes?.[0];
      return first && first.length > max ? first.slice(0, max) + "..." : first;
    };

    return (
      <div key={nodePath}>
        <div
          className={`flex items-center gap-1 px-2 py-1.5 ${hoverLight} cursor-pointer rounded ${
            isSelected ? "bg-info text-info" : ""
          }`}
          style={{ paddingLeft: `${depth * 12 + 8}px` }}
          onClick={() => onNodeClick(node)}
        >
          {hasChildren ? (
            <IconButton
              size="xs"
              className="-m-0.5"
              onClick={(e) => {
                e.stopPropagation();
                onToggleExpand(node);
              }}
            >
              {isExpanded ? (
                <ChevronDown className={`${iconMd} flex-shrink-0`} />
              ) : (
                <ChevronRight className={`${iconMd} flex-shrink-0`} />
              )}
            </IconButton>
          ) : (
            <div className="w-4" />
          )}

          <span className="text-sm truncate flex items-center gap-1.5">
            {frame?.copyFrom && (
              <span title={i18n.t("catalog:selection.copiedFrom", { source: frame.copyFrom })}>
                <Link2 className={`${iconSm} text-blue flex-shrink-0`} />
              </span>
            )}
            {frame?.mirrorOf && (
              <span title={i18n.t("catalog:selection.mirrorOf", { source: frame.mirrorOf })}>
                <Layers className={`${iconSm} text-purple flex-shrink-0`} />
              </span>
            )}
            {(() => {
              const icon = NODE_ICON[node.type];
              if (!icon) return null;
              const { Icon, cls } = icon;
              return <Icon className={`${iconSm} ${cls} flex-shrink-0`} />;
            })()}
            {frame ? (() => {
              const id = idText(frame);
              const regType = frame.modbusRegisterType ?? undefined;
              // The colour conveys the register type, so the row drops the `[holding]` text.
              const tone = frame.protocol !== "modbus" ? protocolTone(frame.protocol) : regType && MODBUS_REGISTER_TONES[regType];
              const keyIsId = id && (frame.protocol === "can" || frame.protocol === "serial");
              const name = keyIsId ? frame.name : node.key;
              const truncatedNote = frame.protocol === "can" ? note(40) : undefined;
              return (
                <span className="flex flex-col">
                  <span className="flex items-center gap-1.5">
                    {id && (
                      <Badge tone={tone} size="sm" mono title={regType} className="font-semibold tabular-nums">
                        {id}
                      </Badge>
                    )}
                    {name && <span>{name}</span>}
                  </span>
                  {truncatedNote && (
                    <span className={`${textSecondary} text-xs italic`}>
                      {truncatedNote}
                    </span>
                  )}
                </span>
              );
            })() : node.type === "mux" && mux ? (() => {
              const truncatedNote = note(30);
              return (
                <span className="flex flex-col">
                  <span className="flex items-center gap-1">
                    <span>{node.key}</span>
                    <span className={`${textSecondary} text-xs`}>
                      ({mux.startBit}:{mux.bitLength})
                    </span>
                  </span>
                  {truncatedNote && (
                    <span className={`${textSecondary} text-xs italic`}>
                      {truncatedNote}
                    </span>
                  )}
                </span>
              );
            })() : node.type === "mux-case" ? (() => {
              const truncatedNote = note(30);
              return (
                <span className="flex flex-col">
                  <span>{node.key}</span>
                  {truncatedNote && (
                    <span className={`${textSecondary} text-xs italic`}>
                      {truncatedNote}
                    </span>
                  )}
                </span>
              );
            })() : node.type === "signal" && signal ? (() => {
              const truncatedNote = note(30);
              const hasStartBit = signal.startBit !== undefined;
              const hasBitLength = signal.bitLength !== undefined;
              // Modbus signals carry a synthesised per-signal register address
              // (frame base + bit offset) — surface it as a badge so the
              // multi-register layout is visible in the tree.
              const sigReg = signal.modbusRegister;
              return (
                <span className="flex flex-col">
                  <span className="flex items-center gap-1">
                    {typeof sigReg === "number" && (
                      <Badge size="sm" mono title={i18n.t("catalog:selection.register")} className="font-semibold tabular-nums">
                        {formatId(sigReg, displayFrameIdFormat)}
                      </Badge>
                    )}
                    <span>{node.key}</span>
                    {hasStartBit && hasBitLength && (
                      <span className={`${textSecondary} text-xs`}>
                        ({signal.startBit}:{signal.bitLength})
                      </span>
                    )}
                  </span>
                  {truncatedNote && (
                    <span className={`${textSecondary} text-xs italic`}>
                      {truncatedNote}
                    </span>
                  )}
                </span>
              );
            })() : node.type === "checksum" && checksum ? (() => {
              const truncatedNote = note(30);
              return (
                <span className="flex flex-col">
                  <span className="flex items-center gap-1">
                    <span>{node.key}</span>
                    <span className="text-purple text-xs font-medium">
                      [{checksum.algorithm}]
                    </span>
                    <span className={`${textSecondary} text-xs`}>
                      {i18n.t("catalog:tree.checksumBytes", { start: checksum.startByte, length: checksum.byteLength })}
                    </span>
                  </span>
                  {truncatedNote && (
                    <span className={`${textSecondary} text-xs italic`}>
                      {truncatedNote}
                    </span>
                  )}
                </span>
              );
            })() : node.type === "node" ? (() => {
              const truncatedNote = note(30);
              return (
                <span className="flex flex-col">
                  <span>{node.key}</span>
                  {truncatedNote && (
                    <span className={`${textSecondary} text-xs italic`}>
                      {truncatedNote}
                    </span>
                  )}
                </span>
              );
            })() : node.type === "section" && node.path[0] === "frame" ? (
              <>
                {nodeLabel(node)}
                <span className="text-xs text-muted tabular-nums">{node.children?.length ?? 0}</span>
              </>
            ) : (
              nodeLabel(node)
            )}
          </span>
        </div>

        {hasChildren && isExpanded && (
          <div>
            {node.children!.map((child) => render(child, depth + 1))}
          </div>
        )}
      </div>
    );
  };

  return render;
}
