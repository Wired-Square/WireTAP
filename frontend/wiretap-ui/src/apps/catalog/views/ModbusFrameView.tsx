// ui/src/apps/catalog/views/ModbusFrameView.tsx

import { useTranslation } from "react-i18next";
import { Pencil, Trash2 } from "../../../components/icons";
import { iconMd } from "../../../styles/spacing";
import { labelSmall, labelSmallMuted, monoBody, bgSurface } from "../../../styles";
import type { TomlNode } from "../types";
import { IconButton } from "../../../components/Button";

export type ModbusFrameViewProps = {
  selectedNode: TomlNode;
  onEditFrame?: (node: TomlNode) => void;
  onDeleteFrame?: (key: string) => void;
};

export default function ModbusFrameView({
  selectedNode,
  onEditFrame,
  onDeleteFrame,
}: ModbusFrameViewProps) {
  const { t } = useTranslation("catalog");
  const frame = selectedNode.metadata!.frame!;
  const inherited = new Set(frame.inheritedFields ?? []);
  const registerNumber = frame.frameId;
  const deviceAddress = frame.modbusDeviceAddress;
  const deviceAddressInherited = inherited.has("deviceAddress");
  const registerType = frame.modbusRegisterType ?? "holding";
  const length = frame.modbusRegisterCount;
  const slave = frame.modbusNode;
  const interval = frame.interval;
  const intervalInherited = inherited.has("interval");
  const notes = frame.notes ?? [];

  return (
    <div className="space-y-6">
      {/* Header with actions */}
      <div className="flex items-center justify-between">
        <div className="flex items-center gap-3">
          <p className="text-sm text-muted">{t("modbusFrame.subtitle")}</p>
          <div className="text-lg font-bold text-primary">
            {selectedNode.key}
          </div>
        </div>
        {(onEditFrame || onDeleteFrame) && (
          <div className="flex gap-2">
            {onEditFrame && (
              <IconButton
                onClick={() => onEditFrame(selectedNode)}
                title={t("modbusFrame.editFrame")}
              >
                <Pencil className={`${iconMd} text-secondary`} />
              </IconButton>
            )}
            {onDeleteFrame && (
              <IconButton
                onClick={() => onDeleteFrame(selectedNode.key)}
                tone="danger"
                title={t("modbusFrame.deleteFrame")}
              >
                <Trash2 className={`${iconMd} text-red`} />
              </IconButton>
            )}
          </div>
        )}
      </div>

      {/* Property cards */}
      <div className="grid grid-cols-2 gap-4">
        <div className={`p-4 ${bgSurface} rounded-lg`}>
          <div className={labelSmallMuted}>
            {t("modbusFrame.registerNumber")}
          </div>
          <div className={monoBody}>
            {registerNumber ?? <span className="text-warning">{t("modbusFrame.notSet")}</span>}
          </div>
        </div>

        <div className={`p-4 ${bgSurface} rounded-lg`}>
          <div className={labelSmallMuted}>
            {t("modbusFrame.deviceAddress")}
            {deviceAddressInherited && (
              <span className="ml-1 text-blue" title={t("modbusFrame.deviceAddressInheritedTooltip")}>
                {t("modbusFrame.deviceAddressInheritedSuffix")}
              </span>
            )}
          </div>
          <div className={monoBody}>
            {deviceAddress ?? <span className="text-warning">{t("modbusFrame.notSet")}</span>}
          </div>
        </div>

        <div className={`p-4 ${bgSurface} rounded-lg`}>
          <div className={labelSmallMuted}>
            {t("modbusFrame.registerType")}
          </div>
          <div className={`${monoBody} capitalize`}>
            {registerType}
          </div>
        </div>

        <div className={`p-4 ${bgSurface} rounded-lg`}>
          <div className={labelSmallMuted}>
            {t("modbusFrame.lengthRegisters")}
          </div>
          <div className={monoBody}>
            {length ?? 1}
          </div>
        </div>

        <div className={`p-4 ${bgSurface} rounded-lg`}>
          <div className={labelSmallMuted}>
            {t("modbusFrame.slave")}
          </div>
          <div className={monoBody}>
            {slave ?? <span className="text-warning">{t("modbusFrame.notSet")}</span>}
          </div>
        </div>

        {interval !== undefined && (
          <div className={`p-4 ${bgSurface} rounded-lg`}>
            <div className={labelSmallMuted}>
              {t("modbusFrame.interval")}
              {intervalInherited && (
                <span className="ml-1 text-blue" title={t("modbusFrame.intervalInheritedTooltip")}>
                  {t("modbusFrame.intervalInheritedSuffix")}
                </span>
              )}
            </div>
            <div className={monoBody}>
              {t("modbusFrame.intervalMs", { ms: interval })}
            </div>
          </div>
        )}
      </div>

      {/* Notes */}
      {notes.length > 0 && (
        <div className={`p-4 ${bgSurface} rounded-lg`}>
          <div className={`${labelSmall} mb-2`}>
            {t("shared.notes")}
          </div>
          <div className="text-sm text-secondary whitespace-pre-wrap">
            {notes.join("\n")}
          </div>
        </div>
      )}

      {/* Signals info */}
      {selectedNode.children && selectedNode.children.length > 0 && (
        <div className="text-sm text-muted">
          {t("modbusFrame.childNodesHint", { count: selectedNode.children.length })}
        </div>
      )}
    </div>
  );
}
