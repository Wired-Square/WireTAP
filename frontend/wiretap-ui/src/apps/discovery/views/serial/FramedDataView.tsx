// ui/src/apps/discovery/views/serial/FramedDataView.tsx
//
// Display and configure framed serial data with ID/source/checksum extraction.

import { useEffect, useState, useMemo, useCallback } from 'react';
import { useTranslation } from 'react-i18next';
import { useDiscoveryStore } from '../../../../stores/discoveryStore';
import { useDiscoverySerialStore, withSerialIds } from '../../../../stores/discoverySerialStore';
import { tlog } from '../../../../api/settings';
import { useDiscoveryUIStore } from '../../../../stores/discoveryUIStore';
import { useSessionStore } from '../../../../stores/sessionStore';
import { useCaptureFrameView } from '../../hooks/useCaptureFrameView';
import type { ProtocolFrames } from '../../../../utils/frameKey';
import type { SerialFrameConfig } from '../../../../utils/frameExport';
import { useResolvedByteIndices, type ByteIndexResolver } from '../../../../hooks/useResolvedByteIndices';
import {
  type ExtractionConfig,
  type ChecksumConfig,
  type DiscoveryChecksumAlgorithm,
  checksumAlgorithmOptions,
} from './serialTypes';
import { byteToHex } from '../../../../utils/byteUtils';
import { formatHumanUs, formatIsoUs, renderDeltaNode } from '../../../../utils/timeFormat';
import { frameCopyMenuItems, frameInspectMenuItem, menuSeparator } from '../../components/frameContextMenuItems';
import { useFrameIdFormat } from '../../../../hooks/useFrameIdFormat';
import FrameDataTable, { type FrameRow } from '../../components/FrameDataTable';
import ContextMenu, { type ContextMenuItem } from '../../../../components/ContextMenu';
import { PaginationToolbar, TimelineSection, FRAME_PAGE_SIZE_OPTIONS, CaptureReadAlert } from '../../components';
import ByteExtractionDialog from './ByteExtractionDialog';
import ChecksumExtractionDialog from './ChecksumExtractionDialog';
import { configFromSerialChecksum, serialChecksumFromConfig } from './checksumConfig';
import { bgSurface, borderDefault } from '../../../../styles';
import { resolvePageSize } from "../../../../utils/pageSize";
import type { TimeDisplayFormat } from "../../../../types/common";
import { Button } from "../../../../components/Button";

// ============================================================================
// Extraction Badge
// ============================================================================

interface ExtractionBadgeProps {
  label: string;
  config: ExtractionConfig | null;
  isActive: boolean;
  onClick: () => void;
  tone: 'cyan' | 'purple' | 'warning';
}

function ExtractionBadge({ label, config, isActive, onClick, tone }: ExtractionBadgeProps) {
  const { t } = useTranslation("discovery");

  // Format the byte range - handle negative indices nicely
  const formatRange = (cfg: ExtractionConfig) => {
    if (cfg.startByte < 0) {
      // Negative index: show as [end-N:end-M]
      const endOffset = cfg.startByte + cfg.numBytes;
      return `[${cfg.startByte}:${endOffset === 0 ? 'end' : endOffset}]`;
    }
    return `[${cfg.startByte}:${cfg.startByte + cfg.numBytes - 1}]`;
  };

  return (
    <Button
      onClick={onClick}
      variant="outline"
      tone={tone}
      size="sm"
      pressed={isActive}
      title={
        config
          ? t("serial.extractionTooltipBytes", {
              start: config.startByte,
              end: config.startByte + config.numBytes - 1,
              endian: config.endianness === 'big' ? 'BE' : 'LE',
            })
          : t("serial.extractionConfigure")
      }
    >
      {label}
      {config && isActive && (
        <span className="ml-1 opacity-75">{formatRange(config)}</span>
      )}
    </Button>
  );
}

// ============================================================================
// Checksum Badge
// ============================================================================

interface ChecksumBadgeProps {
  config: ChecksumConfig | null;
  onClick: () => void;
}

function ChecksumBadge({ config, onClick }: ChecksumBadgeProps) {
  const { t } = useTranslation("discovery");
  const isActive = config !== null;

  const getAlgoLabel = (algo: DiscoveryChecksumAlgorithm) => {
    return checksumAlgorithmOptions(t).find(a => a.value === algo)?.label ?? algo;
  };

  return (
    <Button
      onClick={onClick}
      variant="outline"
      tone="warning"
      size="sm"
      pressed={isActive}
      title={
        config
          ? t("serial.checksumTooltip", {
              algo: getAlgoLabel(config.algorithm),
              start: config.startByte,
              end: config.startByte + config.numBytes,
            })
          : t("serial.checksumConfigure")
      }
    >
      {t("serial.extractionLabelChecksum")}
      {config && isActive && (
        <span className="ml-1 opacity-75">{getAlgoLabel(config.algorithm)}</span>
      )}
    </Button>
  );
}

// ============================================================================
// Colored Hex Bytes Component
// ============================================================================

interface ColoredHexBytesProps {
  bytes: number[];
  idConfig: ExtractionConfig | null;
  srcConfig: ExtractionConfig | null;
  checksumConfig: ChecksumConfig | null;
  incomplete?: boolean;
  resolve: ByteIndexResolver;
}

function ColoredHexBytes({ bytes, idConfig, srcConfig, checksumConfig, incomplete, resolve }: ColoredHexBytesProps) {
  // Build array of byte colors
  const byteColors = useMemo(() => {
    const colors: string[] = new Array(bytes.length).fill(incomplete ? 'text-orange' : 'text-green');
    const paint = (config: ExtractionConfig | null, colour: string) => {
      const start = config ? resolve(config.startByte, bytes.length) : null;
      if (config === null || start === null) return;
      for (let i = start; i < start + config.numBytes && i < bytes.length; i++) colors[i] = colour;
    };
    // Later regions paint over earlier ones: source over id, checksum over both.
    paint(idConfig, 'text-cyan');
    paint(srcConfig, 'text-purple');
    paint(checksumConfig, 'text-amber');
    return colors;
  }, [bytes.length, idConfig, srcConfig, checksumConfig, incomplete, resolve]);

  return (
    <span className="break-all">
      {bytes.map((byte, i) => (
        <span key={i} className={byteColors[i]}>
          {i > 0 ? ' ' : ''}{byteToHex(byte)}
        </span>
      ))}
    </span>
  );
}

// ============================================================================
// Framed Bytes View
// ============================================================================

/** Every frame in the capture: the Framed tab has no picker. */
const ALL_FRAMES: ProtocolFrames[] = [];

interface FramedDataViewProps {
  /** The capture to page — client-side framing's derived one or the session's own (`framedSource`). */
  captureId: string | null;
  /** Owning session, so a live tail refetches as the reader's frames land. */
  sessionId: string | null;
  onAccept: (serialConfig?: SerialFrameConfig) => void | Promise<unknown>;
  onApplyIdMapping: (config: ExtractionConfig) => void;
  onClearIdMapping?: () => void;
  onApplySourceMapping: (config: ExtractionConfig) => void;
  onClearSourceMapping?: () => void;
  accepted: boolean;
  framingMode?: SerialFrameConfig['encoding'];
  displayTimeFormat?: TimeDisplayFormat;
  useLocalTimezone?: boolean;
  isStreaming?: boolean;
  /** A stored source: its capture is complete, so it is paged rather than tailed. */
  isRecorded?: boolean;
}

export default function FramedDataView({ captureId, sessionId, onAccept, onApplyIdMapping, onClearIdMapping, onApplySourceMapping, onClearSourceMapping, accepted, framingMode, displayTimeFormat = 'human', useLocalTimezone = false, isStreaming = false, isRecorded = false }: FramedDataViewProps) {
  const { t } = useTranslation("discovery");
  // Column visibility from UI store (shared with CAN views and ByteView)
  const showBusColumn = useDiscoveryUIStore((s) => s.showBusColumn);
  const showAsciiColumn = useDiscoveryUIStore((s) => s.showAsciiColumn);
  // Read serialConfig from store to initialize extraction configs
  const serialConfig = useDiscoveryStore((s) => s.serialConfig);

  const pageSizeSetting = useDiscoverySerialStore((s) => s.framedPageSize);
  const setPageSize = useDiscoverySerialStore((s) => s.setFramedPageSize);
  const [autoRows, setAutoRows] = useState<number | null>(null);
  const pageSize = resolvePageSize(pageSizeSetting, autoRows);
  // Rust frames into the derived capture under one id; its count moving is the refetch signal.
  const framedCount = useSessionStore((s) => (sessionId ? s.sessions[sessionId]?.framing?.frame_count : undefined) ?? 0);

  const {
    frames,
    captureIndices,
    totalCount,
    isLoading,
    currentPage,
    setCurrentPage,
    pageStartIndex,
    totalPages,
    timeRange: captureTimeRange,
    navigateToTimestamp,
    tailing,
    readFailed,
  } = useCaptureFrameView({
    captureId,
    sessionId,
    isStreaming,
    isCapturePlayback: isRecorded,
    selectedFrames: ALL_FRAMES,
    pageSize,
    tailSize: pageSize,
    revision: framedCount,
  });

  // Extraction configurations - read directly from serial store
  const idConfig = useDiscoverySerialStore((s) => s.frameIdExtractionConfig);
  const srcConfig = useDiscoverySerialStore((s) => s.sourceExtractionConfig);
  // Checksum config is local state since it's only used for TOML export, not stored in serial store
  const [checksumConfig, setChecksumConfig] = useState<ChecksumConfig | null>(null);

  // Dialog state
  const [showIdDialog, setShowIdDialog] = useState(false);
  const [showSrcDialog, setShowSrcDialog] = useState(false);
  const [showChecksumDialog, setShowChecksumDialog] = useState(false);

  // Row context menu — the home of the Inspect action that used to be a per-row
  // calculator icon. Mirrors the Frames and Filtered tabs so all three agree.
  const { format: formatId } = useFrameIdFormat();
  const [contextMenu, setContextMenu] = useState<{
    frame: FrameRow;
    position: { x: number; y: number };
  } | null>(null);

  const handleContextMenu = useCallback((frame: FrameRow, position: { x: number; y: number }) => {
    setContextMenu({ frame, position });
  }, []);

  const closeContextMenu = useCallback(() => setContextMenu(null), []);

  // Serial frames only carry an id when a field has been declared for one, so
  // Copy ID is offered on the same condition the column is. A Modbus RTU message
  // always carries its unit and function.
  const showIdColumn =
    idConfig !== null ||
    (serialConfig?.frame_id_start_byte !== undefined && serialConfig?.frame_id_bytes !== undefined) ||
    frames.some((f) => f.protocol === 'modbus_rtu');

  const contextMenuItems: ContextMenuItem[] = useMemo(() => {
    if (!contextMenu) return [];
    const { frame } = contextMenu;
    return [
      ...frameCopyMenuItems({ frame, t, formatId, includeId: showIdColumn }),
      menuSeparator,
      frameInspectMenuItem(frame, t),
    ];
  }, [contextMenu, showIdColumn, formatId, t]);

  // Sync checksum config from store's serialConfig when it changes
  // (ID and source configs are read directly from serial store, not synced)
  useEffect(() => {
    if (serialConfig?.checksum) {
      setChecksumConfig(configFromSerialChecksum(serialConfig.checksum));
    } else if (!serialConfig) {
      setChecksumConfig(null);
    }
  }, [serialConfig]);

  // Sample frames for the byte-extraction dialogs, which only render 5 preview
  // rows — the current page is a fine source for that.
  const sampleFrames = useMemo(() => frames.slice(0, 50).map(f => f.bytes), [frames]);

  /**
   * Byte just past each declared header field. Hints for where the checksummed
   * range might start — they widen the search, never narrow it.
   */
  const headerBoundaries = useMemo(() => {
    const boundaries: number[] = [];
    for (const cfg of [idConfig, srcConfig]) {
      if (cfg && cfg.startByte >= 0) boundaries.push(cfg.startByte + cfg.numBytes);
    }
    return boundaries;
  }, [idConfig, srcConfig]);

  const timeRange = {
    min: captureTimeRange?.startUs ?? 0,
    max: captureTimeRange?.endUs ?? 0,
    current: frames[0]?.timestamp_us ?? captureTimeRange?.startUs ?? 0,
  };

  const handleApplyIdConfig = (config: ExtractionConfig) => {
    onApplyIdMapping(config);
  };

  const handleClearIdConfig = () => {
    onClearIdMapping?.();
  };

  const handleApplySrcConfig = (config: ExtractionConfig) => {
    onApplySourceMapping(config);
  };

  const handleClearSrcConfig = () => {
    onClearSourceMapping?.();
  };

  const handleApplyChecksumConfig = (config: ChecksumConfig) => {
    setChecksumConfig(config);
    // Checksum is for validation/export only, no frame update needed
  };

  const handleClearChecksumConfig = () => {
    setChecksumConfig(null);
  };

  // Build SerialFrameConfig from extraction configs for TOML export
  const handleAccept = () => {
    const serialConfigToSave: SerialFrameConfig = {
      encoding: framingMode,
    };

    // Add ID extraction config
    if (idConfig) {
      serialConfigToSave.frame_id_start_byte = idConfig.startByte;
      serialConfigToSave.frame_id_bytes = idConfig.numBytes;
      serialConfigToSave.frame_id_byte_order = idConfig.endianness;
    }

    // Add source address config
    if (srcConfig) {
      serialConfigToSave.source_address_start_byte = srcConfig.startByte;
      serialConfigToSave.source_address_bytes = srcConfig.numBytes;
      serialConfigToSave.source_address_byte_order = srcConfig.endianness;
    }

    // Add checksum config (null for the 'unknown' placeholder, which no
    // catalogue can decode)
    if (checksumConfig) {
      serialConfigToSave.checksum = serialChecksumFromConfig(checksumConfig) ?? undefined;
    }

    onAccept(serialConfigToSave);
  };

  // Format time for the table based on settings
  const formatTime = useCallback((timestampUs: number, prevTimestampUs: number | null) => {
    switch (displayTimeFormat) {
      case 'delta-last':
        if (prevTimestampUs === null) return '0.000000s';
        return renderDeltaNode(timestampUs - prevTimestampUs);
      case 'delta-start':
        if (timeRange.min === 0) return '0.000000s';
        return renderDeltaNode(timestampUs - timeRange.min);
      case 'timestamp':
        return formatIsoUs(timestampUs, useLocalTimezone);
      case 'human':
      default:
        return formatHumanUs(timestampUs, useLocalTimezone);
    }
  }, [displayTimeFormat, timeRange.min, useLocalTimezone]);

  // A reader-framed or recorded capture was framed without these configs.
  const [processedFrames, setProcessedFrames] = useState(frames);
  useEffect(() => {
    let cancelled = false;
    withSerialIds(frames, idConfig, srcConfig)
      .then((result) => { if (!cancelled) setProcessedFrames(result); })
      .catch((e) => tlog.info(`[FramedDataView] Serial id extraction failed: ${e}`));
    return () => { cancelled = true; };
  }, [frames, idConfig, srcConfig]);
  const hasSourceAddresses = processedFrames.some(f => f.source_address !== undefined);
  const resolve = useResolvedByteIndices(
    [idConfig, srcConfig, checksumConfig].flatMap((c) => (c ? [c.startByte] : [])),
    processedFrames.map((f) => f.bytes.length),
  );

  // Custom byte renderer with extraction region coloring
  const renderColoredBytes = useCallback((frame: FrameRow) => {
    return (
      <ColoredHexBytes
        bytes={frame.bytes}
        idConfig={idConfig}
        srcConfig={srcConfig}
        checksumConfig={checksumConfig}
        incomplete={frame.incomplete}
        resolve={resolve}
      />
    );
  }, [idConfig, srcConfig, checksumConfig, resolve]);

  return (
    <div className="flex flex-col h-full overflow-hidden">
      {/* Toolbar - hidden after accepting */}
      {!accepted && captureId !== null && (
        <div className={`flex-shrink-0 px-3 py-2 border-b ${borderDefault} ${bgSurface} flex items-center gap-3`}>
          {/* Extraction Badges */}
          <ExtractionBadge
            label={t("serial.extractionLabelId")}
            config={idConfig}
            isActive={idConfig !== null}
            onClick={() => setShowIdDialog(true)}
            tone="cyan"
          />
          <ExtractionBadge
            label={t("serial.extractionLabelSource")}
            config={srcConfig}
            isActive={srcConfig !== null}
            onClick={() => setShowSrcDialog(true)}
            tone="purple"
          />
          <ChecksumBadge
            config={checksumConfig}
            onClick={() => setShowChecksumDialog(true)}
          />

          <div className="flex-1" />

          <Button
            onClick={handleAccept}
            variant="solid"
            tone="success"
          >
            {t("serial.accept")}
          </Button>
        </div>
      )}

      {!tailing && totalCount > 0 && (
        <PaginationToolbar
          currentPage={currentPage}
          totalPages={totalPages}
          pageSize={pageSizeSetting}
          pageSizeOptions={FRAME_PAGE_SIZE_OPTIONS}
          allowAuto
          onPageChange={setCurrentPage}
          onPageSizeChange={(size) => {
            setPageSize(size);
            setCurrentPage(0);
          }}
          isLoading={isLoading}
        />
      )}

      {/* Timeline Scrubber - shown after accepting, when paging, with multiple frames */}
      <TimelineSection
        show={accepted && !tailing && totalCount > 1}
        minTimeUs={timeRange.min}
        maxTimeUs={timeRange.max}
        currentTimeUs={timeRange.current}
        onPositionChange={navigateToTimestamp}
        displayTimeFormat={displayTimeFormat}
        streamStartTimeUs={timeRange.min}
        useLocalTimezone={useLocalTimezone}
      />

      {readFailed && <CaptureReadAlert />}
      {/* Frame Table */}
      <FrameDataTable
        displayTimeFormat={displayTimeFormat}
        useLocalTimezone={useLocalTimezone}
        frames={processedFrames}
        captureIndices={captureIndices}
        pageStartIndex={pageStartIndex}
        formatTime={formatTime}
        showSourceAddress={hasSourceAddresses}
        sourceByteCount={srcConfig?.numBytes ?? 2}
        renderBytes={renderColoredBytes}
        emptyMessage={isLoading ? t("serial.loadingFrames") : accepted ? t("serial.framingAccepted") : t("serial.applyFramingHint")}
        showAscii={showAsciiColumn}
        showBus={showBusColumn}
        autoFit={pageSizeSetting === "auto"}
        onFitChange={setAutoRows}
        showId={showIdColumn}
        onContextMenu={handleContextMenu}
      />

      {contextMenu && (
        <ContextMenu
          items={contextMenuItems}
          position={contextMenu.position}
          onClose={closeContextMenu}
        />
      )}

      {/* Extraction Dialogs */}
      <ByteExtractionDialog
        isOpen={showIdDialog}
        onClose={() => setShowIdDialog(false)}
        title={t("serial.frameIdExtractionTitle")}
        sampleFrames={sampleFrames}
        initialConfig={idConfig ?? { startByte: 0, numBytes: 2, endianness: 'big' }}
        onApply={handleApplyIdConfig}
        onClear={idConfig ? handleClearIdConfig : undefined}
        color="cyan"
      />
      <ByteExtractionDialog
        isOpen={showSrcDialog}
        onClose={() => setShowSrcDialog(false)}
        title={t("serial.sourceAddressExtractionTitle")}
        sampleFrames={sampleFrames}
        initialConfig={srcConfig ?? { startByte: 2, numBytes: 2, endianness: 'big' }}
        onApply={handleApplySrcConfig}
        onClear={srcConfig ? handleClearSrcConfig : undefined}
        color="purple"
      />
      <ChecksumExtractionDialog
        isOpen={showChecksumDialog}
        onClose={() => setShowChecksumDialog(false)}
        sampleFrames={sampleFrames}
        captureId={captureId}
        captureFrameCount={totalCount}
        initialConfig={checksumConfig}
        headerBoundaries={headerBoundaries}
        onApply={handleApplyChecksumConfig}
        onClear={checksumConfig ? handleClearChecksumConfig : undefined}
      />
    </div>
  );
}
