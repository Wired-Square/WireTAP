// ui/src/dialogs/ToolboxDialog.tsx

import { ListOrdered, GitCompare, Play, Loader2, Radio, Binary, ShieldCheck, Radar, Network, ScanSearch, Stethoscope } from "../components/icons";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import type { TFunction } from "i18next";
import { iconMd, iconLg } from "../styles/spacing";
import Dialog, { DialogBody } from "../components/Dialog";
import { useDiscoveryStore, TOOL_TAB_CONFIG, type ToolboxView } from "../stores/discoveryStore";
import { borderDefault, spaceYSmall, textSecondary } from "../styles";
import MessageOrderToolPanel from "../apps/discovery/views/tools/MessageOrderToolPanel";
import ChangesToolPanel from "../apps/discovery/views/tools/ChangesToolPanel";
import SerialFramingToolPanel from "../apps/discovery/views/tools/SerialFramingToolPanel";
import SerialPayloadToolPanel from "../apps/discovery/views/tools/SerialPayloadToolPanel";
import ChecksumDiscoveryToolPanel from "../apps/discovery/views/tools/ChecksumDiscoveryToolPanel";
import ModbusRegisterScanPanel from "../apps/discovery/views/tools/ModbusRegisterScanPanel";
import ModbusUnitIdScanPanel from "../apps/discovery/views/tools/ModbusUnitIdScanPanel";
import ModbusFunctionCodePanel from "../apps/discovery/views/tools/ModbusFunctionCodePanel";
import type { FcProbeConfig, ModbusScanConfig, UnitIdScanConfig } from "../api/io";
import {
  toolNeeds,
  isToolApplicable,
  hasToolData,
  type SessionShape,
  type ToolDataCounts,
} from "./toolboxGating";
import { Button } from "../components/Button";
import { Listbox, Option } from "../components/Listbox";

type ToolConfig = {
  id: ToolboxView;
  /** Translation key suffix under `toolbox.tools.*` */
  i18nKey: string;
  icon: React.ComponentType<{ className?: string }>;
  /** For serial tools: 'bytes' requires raw bytes, 'frames' requires framed data */
  serialRequires?: 'bytes' | 'frames';
  /** For modbus tools: requires a modbus_tcp profile */
  modbusRequires?: boolean;
  /** Reads the whole capture, whatever is selected */
  wholeCapture?: boolean;
};

const tools: ToolConfig[] = [
  { id: "message-order", i18nKey: "messageOrder", icon: ListOrdered },
  { id: "changes", i18nKey: "changes", icon: GitCompare },
  { id: "checksum-discovery", i18nKey: "checksumDiscovery", icon: ShieldCheck },
  { id: "uds-conversations", i18nKey: "udsConversations", icon: Stethoscope, wholeCapture: true },
  { id: "serial-framing", i18nKey: "serialFraming", icon: Binary, serialRequires: 'bytes' },
  { id: "serial-payload", i18nKey: "serialPayload", icon: Radio, serialRequires: 'frames' },
  { id: "modbus-function-codes", i18nKey: "modbusFunctionCodes", icon: ScanSearch, modbusRequires: true },
  { id: "modbus-register-scan", i18nKey: "modbusRegisterScan", icon: Radar, modbusRequires: true },
  { id: "modbus-unit-scan", i18nKey: "modbusUnitScan", icon: Network, modbusRequires: true },
];

/** Modbus tools produce data (or answer a question) rather than analysing a
 *  selection, so they don't get the "run on N selected frames" footer. */
function isModbusScanTool(id: ToolboxView): boolean {
  return id === 'modbus-register-scan' || id === 'modbus-unit-scan' || id === 'modbus-function-codes';
}

type Props = {
  onClose: () => void;
  selectedCount: number;
  frameCount: number;
  /** True when the source emits a raw byte stream — gates the byte view and Serial Framing */
  isSerialMode?: boolean;
  /** True when the session's protocol is serial, however it delivers its data. A source
   *  that frames in the backend has serial frames without ever emitting raw bytes. */
  isSerialProtocol?: boolean;
  /** True when the Filtered tab is active — analysis will target filtered-out IDs */
  isFilteredView?: boolean;
  /** Number of serial frames (framedData + frames) available for analysis */
  serialFrameCount?: number;
  /** Number of raw serial bytes available (before framing) */
  serialBytesCount?: number;
  /** The session's byte capture — what the Serial Framing tool scores */
  serialBytesCaptureId?: string | null;
  /** A source is selected — lists the Modbus tools but withholds them (see SessionShape) */
  hasSource?: boolean;
  /** Called when a modbus register scan should start */
  onStartModbusScan?: (config: ModbusScanConfig) => void;
  /** Called when a modbus unit ID scan should start */
  onStartModbusUnitIdScan?: (config: UnitIdScanConfig) => void;
  /** Called when a modbus function-code probe should start */
  onStartModbusFcProbe?: (config: FcProbeConfig, deviceName: string) => void;
};

function getSelectionText(
  t: TFunction,
  activeTool: ToolboxView | null,
  count: number,
  isSerialMode: boolean,
  isFilteredView: boolean,
): string {
  if (activeTool === "serial-framing") {
    return t("toolbox.selection.bytes", { count });
  }
  if (isSerialMode) {
    return isFilteredView
      ? t("toolbox.selection.framesFilteredAvailable", { count })
      : t("toolbox.selection.framesAvailable", { count });
  }
  return isFilteredView
    ? t("toolbox.selection.framesFilteredSelected", { count })
    : t("toolbox.selection.framesSelected", { count });
}

export default function ToolboxDialog({
  onClose,
  selectedCount,
  frameCount,
  isSerialMode = false,
  isSerialProtocol = false,
  isFilteredView = false,
  serialFrameCount = 0,
  serialBytesCount = 0,
  serialBytesCaptureId = null,
  hasSource = false,
  onStartModbusScan,
  onStartModbusUnitIdScan,
  onStartModbusFcProbe,
}: Props) {
  const { t } = useTranslation("dialogs");
  const activeView = useDiscoveryStore((s) => s.toolbox.activeView);
  const isRunning = useDiscoveryStore((s) => s.toolbox.isRunning);
  const setActiveView = useDiscoveryStore((s) => s.setActiveView);
  const runAnalysis = useDiscoveryStore((s) => s.runAnalysis);
  const setSerialActiveTab = useDiscoveryStore((s) => s.setSerialActiveTab);

  const activeTool = activeView !== "frames" ? activeView : null;

  const session: SessionShape = {
    isSerialMode,
    isSerialProtocol,
    hasSource,
  };
  const counts: ToolDataCounts = { frameCount, serialFrameCount, serialBytesCount };

  const availableTools = tools.filter((tool) => isToolApplicable(tool, session));
  const isToolAvailable = (tool: ToolConfig): boolean => hasToolData(tool, session, counts);

  /**
   * The selected tool, but only while it is actually runnable.
   *
   * `activeView` is store state that outlives both the dialog and the session it
   * was chosen under, and nothing resets it — so "selected" and "available" can
   * disagree. Everything below reads this rather than `activeTool`, because a
   * selection the gate has withdrawn must not collapse the list (leaving one
   * disabled button and no click that expands it again) nor render its options
   * panel, which would offer to start a sweep the gate exists to prevent.
   */
  const selectedTool = availableTools.find(
    (tool) => tool.id === activeTool && isToolAvailable(tool)
  );
  const effectiveTool = selectedTool?.id ?? null;

  // Picking a tool collapses the list to that one, so the options panel below it
  // gets the dialog's height instead of eight buttons nobody is reading. Clicking
  // it again is what brings the list back — the same click that already deselected
  // it. A pick kept from an earlier opening shows every tool.
  const [collapsed, setCollapsed] = useState(false);
  const visibleTools = selectedTool && collapsed ? [selectedTool] : availableTools;

  const getEffectiveCount = (): number => {
    if (!selectedTool) return 0;
    switch (toolNeeds(selectedTool)) {
      case 'modbus': return 0;
      case 'serial-bytes': return serialBytesCount;
      case 'serial-frames': return serialFrameCount;
      case 'frames': return selectedTool.wholeCapture ? frameCount : selectedCount;
    }
  };

  const effectiveSelectedCount = getEffectiveCount();

  const getDisabledReason = (tool: ToolConfig): string | null => {
    switch (toolNeeds(tool)) {
      case 'modbus':
        return hasSource ? t("toolbox.disabledReasons.modbusHasSource") : null;
      case 'serial-bytes':
        return serialBytesCount === 0 ? t("toolbox.disabledReasons.noBytes") : null;
      case 'serial-frames':
        return serialFrameCount === 0 ? t("toolbox.disabledReasons.needFraming") : null;
      case 'frames':
        return frameCount === 0 ? t("toolbox.disabledReasons.noFrames") : null;
    }
  };

  const handleToolClick = (toolId: ToolboxView) => {
    const tool = tools.find(t => t.id === toolId);
    if (!tool || !isToolAvailable(tool)) return;
    const picked = activeView !== toolId;
    setActiveView(picked ? toolId : "frames");
    setCollapsed(picked);
  };

  const handleRunAnalysis = async () => {
    if (effectiveSelectedCount === 0 || isRunning || !effectiveTool) return;
    await runAnalysis(serialBytesCaptureId);
    onClose();
    if (effectiveTool === "serial-framing" || effectiveTool === "serial-payload") {
      const config = TOOL_TAB_CONFIG[effectiveTool];
      if (config) {
        setSerialActiveTab(config.tabId);
      }
    }
  };

  /** Every scan tool hands off and closes; only the callback differs. */
  const runAndClose =
    <A extends unknown[]>(start?: (...args: A) => void) =>
    (...args: A) => {
      start?.(...args);
      onClose();
    };

  const isActiveModbusScan = effectiveTool != null && isModbusScanTool(effectiveTool);

  return (
    <Dialog isOpen onClose={onClose} size="lg" title={t("toolbox.titleAnalysisAndScanning")}>
      <DialogBody className={spaceYSmall}>
        {/* Tool selection */}
        <Listbox className="p-0 gap-2">
          {visibleTools.map((tool) => {
            const Icon = tool.icon;
            const isActive = effectiveTool === tool.id;
            const isDisabled = !isToolAvailable(tool);
            const disabledReason = getDisabledReason(tool);
            const label = t(`toolbox.tools.${tool.i18nKey}.label`);
            const description = t(`toolbox.tools.${tool.i18nKey}.description`);

            return (
              <Option
                key={tool.id}
                selected={isActive}
                tone="purple"
                disabled={isDisabled}
                className="items-start"
                title={disabledReason ?? (isActive ? t("toolbox.showAllTools") : label)}
                onClick={() => handleToolClick(tool.id)}
              >
                <Icon className={`${iconLg} mt-0.5 flex-shrink-0 ${isActive ? "text-purple" : "text-secondary"}`} />
                <div>
                  <div className="font-medium text-sm">{label}</div>
                  <div className={`text-xs mt-0.5 ${isActive ? "text-purple opacity-70" : "text-muted"}`}>
                    {description}
                  </div>
                </div>
              </Option>
            );
          })}
        </Listbox>

        {/* Tool-specific options panel */}
        {effectiveTool && !selectedTool?.wholeCapture && (
          <div className={`border-t ${borderDefault} pt-3`}>
            {effectiveTool === "message-order" && <MessageOrderToolPanel />}
            {effectiveTool === "changes" && <ChangesToolPanel />}
            {effectiveTool === "checksum-discovery" && <ChecksumDiscoveryToolPanel />}
            {effectiveTool === "serial-framing" && <SerialFramingToolPanel bytesCount={serialBytesCount} />}
            {effectiveTool === "serial-payload" && <SerialPayloadToolPanel framesCount={serialFrameCount} />}
            {effectiveTool === "modbus-function-codes" && (
              <ModbusFunctionCodePanel onStartProbe={runAndClose(onStartModbusFcProbe)} />
            )}
            {effectiveTool === "modbus-register-scan" && (
              <ModbusRegisterScanPanel onStartScan={runAndClose(onStartModbusScan)} />
            )}
            {effectiveTool === "modbus-unit-scan" && (
              <ModbusUnitIdScanPanel onStartScan={runAndClose(onStartModbusUnitIdScan)} />
            )}
          </div>
        )}

        {/* Selection count and run button (for analysis tools, not modbus scan) */}
        {effectiveTool && !isActiveModbusScan && (
          <div className={`border-t ${borderDefault} pt-3 ${spaceYSmall}`}>
            <div className={`text-sm ${textSecondary}`}>
              {selectedTool?.wholeCapture
                ? t("toolbox.selection.wholeCapture")
                : getSelectionText(t, effectiveTool, effectiveSelectedCount, isSerialMode, isFilteredView)}
            </div>
            <Button
              onClick={handleRunAnalysis}
              disabled={effectiveSelectedCount === 0 || isRunning}
              variant="solid"
              tone="purple"
              size="lg"
              className="w-full"
            >
              {isRunning ? (
                <Loader2 className={`${iconMd} animate-spin`} />
              ) : (
                <Play className={iconMd} />
              )}
              {isRunning ? t("toolbox.running") : t("toolbox.runAnalysis")}
            </Button>
          </div>
        )}

        {/* Help text when no tool selected */}
        {!effectiveTool && availableTools.some((tool) => isToolAvailable(tool)) && (
          <div className={`text-xs ${textSecondary} text-center py-2`}>
            {t("toolbox.selectTool")}
          </div>
        )}

        {/* Help text when no data */}
        {!availableTools.some(t => isToolAvailable(t)) && (
          <div className={`text-xs ${textSecondary} text-center py-2`}>
            {isSerialMode ? t("toolbox.noDataSerial") : t("toolbox.noDataDefault")}
          </div>
        )}
      </DialogBody>
    </Dialog>
  );
}
