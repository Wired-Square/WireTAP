// ui/src/apps/catalog/views/NodeView.tsx

import React from "react";
import { useTranslation } from "react-i18next";
import i18n from "../../../i18n";
import { Plus, Trash2, Pencil } from "../../../components/icons";
import { iconMd, flexRowGap2 } from "../../../styles/spacing";
import { caption, labelSmallMuted, monoBody, textMedium, bgSurface, sectionHeaderText, emptyStateText } from "../../../styles";
import type { TomlNode } from "../types";
import type { Frame, Mux, NodeDef } from "../../../types/catalogModel";
import { useCatalogEditorStore } from "../../../stores/catalogEditorStore";
import { formatFrameId, type FormattedId } from "../utils";
import { spacedHex } from "../../../utils/byteUtils";
import { protocolLabel, protocolTone } from "../../../utils/profileTraits";
import { Badge } from "../../../components/Badge";
import { Button, IconButton } from "../../../components/Button";
import { Card } from "../../../components/Card";
import { hasFrames, usesUds } from "../model";
import UdsTablesSection, { type UdsTablesSectionProps } from "./UdsTablesSection";

export type NodeViewProps = {
  selectedNode: TomlNode;
  onSelectPath: (path: string[]) => void;
  onAddCanFrameForNode?: (nodeName: string) => void;
  onAddUdsFrameForNode?: (nodeName: string) => void;
  onAddRegisterForSlave?: (slaveAddress: number) => void;
  onEditNode?: (node: NodeDef) => void;
  onDeleteNode?: (nodeName: string) => void;
  onRequestDeleteFrame?: (frame: Frame) => void;
  onRequestDeleteSignal?: (idKey: string, index: number, parentPath: string[], signalName?: string) => void;
  displayFrameIdFormat?: "hex" | "decimal";
} & Pick<UdsTablesSectionProps, "onEditEntry" | "onRemoveEntry">;

type FrameSignal = {
  name: string;
  startBit?: number;
  bitLength?: number;
  location?: string;
  path: string[];
  parentPath: string[];
  index: number;
};

type FrameWithSignals = {
  frame: Frame;
  signals: FrameSignal[];
};

/** A node's registers, then its CAN frames, then its UDS frames, each by id. */
function framesOf(frames: Frame[], node: string): Frame[] {
  const owned = [
    frames.filter((f) => f.protocol === "modbus" && (f.modbusNamedNode ?? f.modbusNode) === node),
    frames.filter((f) => f.protocol === "can" && f.transmitter === node),
    frames.filter((f) => f.protocol === "uds" && f.udsNode === node),
  ];
  return owned.flatMap((list) => list.sort((a, b) => a.frameId - b.frameId));
}

function rowId(frame: Frame, display: "hex" | "decimal"): FormattedId {
  return frame.protocol === "uds" && frame.udsRequest
    ? { primary: spacedHex(frame.udsRequest), secondary: frame.key }
    : formatFrameId(frame, display);
}

/** A frame's own signals, its own mux cases' depth first, each with its document path. */
function ownSignals(frame: Frame): FrameSignal[] {
  const framePath = ["frame", frame.protocol, frame.key];
  const out: FrameSignal[] = [];
  const push = (signals: Frame["signals"], parentPath: string[], location: string) =>
    signals.forEach((s, index) => {
      if (s.inherited) return;
      out.push({
        name: s.name || i18n.t("catalog:tree.fallback.signal", { number: index + 1 }),
        startBit: s.startBit ?? undefined,
        bitLength: s.bitLength ?? undefined,
        location,
        path: [...parentPath, "signals", String(index)],
        parentPath,
        index,
      });
    });
  const walk = (mux: Mux, muxPath: string[], prefix: string | null) => {
    for (const [k, c] of Object.entries(mux.cases)) {
      const muxCase = i18n.t("catalog:nodeView.locationCase", { value: k });
      const location = prefix ? `${prefix} • ${muxCase}` : muxCase;
      push(c.signals, [...muxPath, k], location);
      if (c.mux) walk(c.mux, [...muxPath, k, "mux"], location);
    }
  };
  push(frame.signals, framePath, i18n.t("catalog:nodeView.locationFrame"));
  if (frame.mux && !frame.inheritedFields?.includes("mux")) walk(frame.mux, [...framePath, "mux"], null);
  return out;
}

export default function NodeView({
  selectedNode,
  onSelectPath,
  onAddCanFrameForNode,
  onAddUdsFrameForNode,
  onAddRegisterForSlave,
  onEditNode,
  onDeleteNode,
  onRequestDeleteFrame,
  onRequestDeleteSignal,
  displayFrameIdFormat = "hex",
  onEditEntry,
  onRemoveEntry,
}: NodeViewProps) {
  const { t } = useTranslation("catalog");
  const nodeName = selectedNode.key;
  const nodeDef = selectedNode.metadata!.nodeDef!;
  const { deviceAddress, unreadableAddress, notes: nodeNotes } = nodeDef;
  const catalog = useCatalogEditorStore((s) => s.tree.catalog);
  const framesForNode = React.useMemo<FrameWithSignals[]>(
    () =>
      framesOf(catalog?.frames ?? [], nodeName).map((frame) => ({ frame, signals: ownSignals(frame) })),
    [catalog, nodeName]
  );
  const hasAddress = deviceAddress != null || unreadableAddress != null;
  const withRegisters = hasAddress || framesForNode.some(({ frame }) => frame.protocol === "modbus");
  const withCan = !hasAddress || !!catalog?.can || hasFrames(catalog, "can");
  const withUds = usesUds(catalog);
  const isOnlySlave = withRegisters && !withCan && !withUds;
  const mixesProtocols = new Set(framesForNode.map(({ frame }) => frame.protocol)).size > 1;
  const [title, heading, empty] = isOnlySlave
    ? ["nodeView.slave", "nodeView.registersOnSlave", "nodeView.noRegisters"]
    : withRegisters
      ? ["nodeView.node", "nodeView.registersAndFrames", "nodeView.noRegistersOrFrames"]
      : withUds
        ? ["nodeView.transmittingNode", "nodeView.canAndUdsFrames", "nodeView.noCanOrUdsFrames"]
        : ["nodeView.transmittingNode", "nodeView.transmittedFrames", "nodeView.noTransmittedFrames"];

  return (
    <div className="space-y-4">
      <div className="flex items-center justify-between">
        <h3 className="text-lg font-semibold text-primary">
          {t(title)}
        </h3>

        <div className={flexRowGap2}>
          {[
            { label: t("nodeView.addRegister"), add: deviceAddress != null && onAddRegisterForSlave && (() => onAddRegisterForSlave(deviceAddress)) },
            { label: t("nodeView.addCanFrame"), add: withCan && onAddCanFrameForNode && (() => onAddCanFrameForNode(nodeName)) },
            { label: t("nodeView.addUdsFrame"), add: withUds && onAddUdsFrameForNode && (() => onAddUdsFrameForNode(nodeName)) },
          ].map(({ label, add }) =>
            add ? (
              <Button
                key={label}
                onClick={add}
                variant="solid"
                tone="primary"
                size="sm"
                title={label}
              >
                <Plus className={iconMd} />
                {label}
              </Button>
            ) : null,
          )}

          {onEditNode && (
            <IconButton
              onClick={() => onEditNode(nodeDef)}
              title={t("nodeView.edit")}
            >
              <Pencil className={`${iconMd} text-secondary`} />
            </IconButton>
          )}

          {onDeleteNode && (
            <IconButton
              onClick={() => onDeleteNode(nodeName)}
              tone="danger"
              title={t("nodeView.deleteTooltip")}
            >
              <Trash2 className={`${iconMd} text-red`} />
            </IconButton>
          )}
        </div>
      </div>

      <div className={`p-4 ${bgSurface} rounded-lg`}>
        <div className={labelSmallMuted}>{t("metaView.name")}</div>
        <div className={monoBody}>{nodeName}</div>
      </div>

      {hasAddress && (
        <div className={`p-4 ${bgSurface} rounded-lg`}>
          <div className={labelSmallMuted}>{t("nodeView.deviceAddress")}</div>
          <div className={monoBody}>
            {deviceAddress ?? <span className="text-warning">{t("nodeView.unreadableAddress", { value: unreadableAddress })}</span>}
          </div>
        </div>
      )}

      {nodeNotes && (
        <div className={`p-3 ${bgSurface} rounded-lg`}>
          <div className={labelSmallMuted}>{t("shared.notes")}</div>
          <div className="text-sm text-secondary whitespace-pre-wrap">
            {nodeNotes.join("\n")}
          </div>
        </div>
      )}

      <div className="space-y-2">
        <div className={sectionHeaderText}>
          {t(heading, { count: framesForNode.length })}
        </div>

        {framesForNode.length === 0 ? (
          <div className="text-sm text-muted">
            {t(empty)}
          </div>
        ) : (
          framesForNode.map(({ frame, signals }) => (
            <Card key={`${frame.protocol}.${frame.key}`} padding="lg">
              {(() => {
                const formatted = rowId(frame, displayFrameIdFormat);
                return (
              <div className="flex items-center justify-between mb-2">
                <div className="font-medium text-primary flex items-center gap-2">
                  <span>🔖</span>
                  {mixesProtocols && (
                    <Badge tone={protocolTone(frame.protocol)} size="sm">{protocolLabel(frame.protocol)}</Badge>
                  )}
                  <span className={flexRowGap2}>
                    {formatted.primary}
                    {formatted.secondary && (
                      <span className={caption}>
                        ({formatted.secondary})
                      </span>
                    )}
                  </span>
                </div>
                <div className={flexRowGap2}>
                  <div className={caption}>
                    {t("nodeView.bytesUnit", { count: frame.length })}
                  </div>
                  {onEditNode && (
                    <IconButton
                      onClick={() => onSelectPath(["frame", frame.protocol, frame.key])}
                      title={t("nodeView.editFrame")}
                    >
                      <Pencil className={`${iconMd} text-secondary`} />
                    </IconButton>
                  )}
                  {onRequestDeleteFrame && (
                    <IconButton
                      onClick={() => onRequestDeleteFrame(frame)}
                      tone="danger"
                      title={t("nodeView.deleteFrame")}
                    >
                      <Trash2 className={`${iconMd} text-red`} />
                    </IconButton>
                  )}
                </div>
              </div>
                );
              })()}

              {signals.length === 0 ? (
                <div className={emptyStateText}>{t("nodeView.noSignals")}</div>
              ) : (
                <div className="space-y-2">
                  {signals.map((signal, idx) => (
                    <div key={`${signal.name}-${idx}`} className="flex items-start gap-3">
                      <div className="flex-1">
                        <div className={`${textMedium} flex items-center gap-2`}>
                          <span>⚡</span>
                          {signal.name}
                        </div>
                        <div className={caption}>
                          {signal.bitLength
                            ? t("nodeView.bitsRangeWithLength", {
                                start: signal.startBit ?? 0,
                                end: (signal.startBit ?? 0) + signal.bitLength - 1,
                                length: signal.bitLength,
                              })
                            : t("nodeView.bitsRange", {
                                start: signal.startBit ?? 0,
                                end: (signal.startBit ?? 0) - 1,
                              })}
                          {signal.location ? ` • ${signal.location}` : ""}
                        </div>
                      </div>
                      <div className="flex items-center gap-1">
                        {onEditNode && (
                          <IconButton
                            onClick={() => onSelectPath(signal.path)}
                            title={t("nodeView.editSignal")}
                          >
                            <Pencil className={`${iconMd} text-secondary`} />
                          </IconButton>
                        )}
                        {onRequestDeleteSignal && (
                          <IconButton
                            onClick={() =>
                              onRequestDeleteSignal(
                                frame.key,
                                signal.index,
                                signal.parentPath,
                                signal.name
                              )
                            }
                            tone="danger"
                            title={t("nodeView.deleteSignal")}
                          >
                            <Trash2 className={`${iconMd} text-red`} />
                          </IconButton>
                        )}
                      </div>
                    </div>
                  ))}
                </div>
              )}
            </Card>
          ))
        )}
      </div>

      {withUds && (
        <UdsTablesSection
          tables={nodeDef.uds}
          node={nodeName}
          onEditEntry={onEditEntry}
          onRemoveEntry={onRemoveEntry}
        />
      )}
    </div>
  );
}
