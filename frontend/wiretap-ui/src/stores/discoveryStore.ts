// ui/src/stores/discoveryStore.ts
//
// Re-export layer that combines all discovery sub-stores.
// Provides backward compatibility - existing imports continue to work.
//
// Sub-stores:
// - discoveryFrameStore.ts - frame data, selection, buffer mode
// - discoveryUIStore.ts - UI state, dialogs, playback, time range
// - discoverySerialStore.ts - serial bytes, framing
// - discoveryToolboxStore.ts - analysis tools, the catalogue draft

import { useDiscoveryFrameStore, type FrameInfo } from './discoveryFrameStore';
import { useDiscoveryUIStore } from './discoveryUIStore';
import { useDiscoverySerialStore } from './discoverySerialStore';
import { useDiscoveryToolboxStore } from './discoveryToolboxStore';
import type { FrameMessage } from '../types/frame';
import { groupKeysByProtocol } from '../utils/frameKey';
import { tlog } from '../api/settings';

// Re-export types for backward compatibility
export type { FrameMessage } from '../types/frame';
export type { FrameInfo } from './discoveryFrameStore';
export type { FrameMetadata, PlaybackSpeed } from './discoveryUIStore';
export type {
  SerialBytesEntry,
  FramingConfig,
  RawBytesDisplayMode,
  RawBytesViewConfig,
  SerialViewConfig,
  ByteExtractionConfig,
  SerialTabId,
} from './discoverySerialStore';
export type {
  ToolboxView,
  MessageOrderOptions,
  ChangesOptions,
  ChangesResult,
  SerialFramingResult,
  SerialPayloadResult,
  ToolboxState,
} from './discoveryToolboxStore';
export { TOOL_TAB_CONFIG } from './discoveryToolboxStore';

// Re-export sub-stores for direct access
export { useDiscoveryFrameStore } from './discoveryFrameStore';
export { useDiscoveryUIStore } from './discoveryUIStore';
export { useDiscoverySerialStore } from './discoverySerialStore';
export { useDiscoveryToolboxStore } from './discoveryToolboxStore';

/** A single byte with its precise timestamp from backend */
export type TimestampedByte = {
  byte: number;
  timestamp_us: number;
  /** Bus/interface number (for multi-source sessions) */
  bus?: number;
};

// Combined state type for backward compatibility
// All Map/Set keys are composite frame keys (e.g. "can:256", "modbus:5013").
type CombinedDiscoveryState = {
  // Frame store
  frameVersion: number;
  frameInfoMap: Map<string, FrameInfo>;
  selectedFrames: Set<string>;
  seenIds: Set<string>;
  captureMode: { enabled: boolean; totalFrames: number };
  renderFrozen: boolean;

  // UI store
  serialConfig: import('../utils/frameExport').SerialFrameConfig | null;

  // Serial store
  framingConfig: import('./discoverySerialStore').FramingConfig | null;

  // Toolbox store
  toolbox: import('./discoveryToolboxStore').ToolboxState;
  draft: import('../api/drafting').Draft | null;

  // Combined actions
  toggleFrameSelection: (id: string) => void;
  setSerialConfig: (config: import('../utils/frameExport').SerialFrameConfig | null) => void;

  // Serial actions
  setFramingConfig: (config: import('./discoverySerialStore').FramingConfig | null) => void;
  acceptFraming: () => Promise<void>;
  resetFraming: () => void;
  applyFrameIdMapping: (config: import('./discoverySerialStore').ByteExtractionConfig) => void;
  clearFrameIdMapping: () => void;
  applySourceMapping: (config: import('./discoverySerialStore').ByteExtractionConfig) => void;
  clearSourceMapping: () => void;
  setSerialActiveTab: (tab: import('./discoverySerialStore').SerialTabId) => void;
  setMinFrameLength: (length: number) => void;

  // Toolbox actions
  setActiveView: (view: import('./discoveryToolboxStore').ToolboxView) => void;
  updateMessageOrderOptions: (options: Partial<import('./discoveryToolboxStore').MessageOrderOptions>) => void;
  updateChangesOptions: (options: Partial<import('./discoveryToolboxStore').ChangesOptions>) => void;
  updateChecksumDiscoveryOptions: (options: Partial<import('../api/checksums').ChecksumScanOptions>) => void;
  clearToolResult: (toolTabId: string) => void;
  /** `bytesCaptureId` is the session's byte capture — only the Serial Framing tool reads it. */
  runAnalysis: (bytesCaptureId?: string | null) => Promise<void>;
};

/** Every frame of a capture, in 50k pages: the payloads Serial Payload reads. */
async function fetchCaptureFrames(captureId: string): Promise<FrameMessage[]> {
  const { getCaptureFramesPaginatedFiltered, CAPTURE_PAGE_SIZE } = await import('../api/capture');
  const frames: FrameMessage[] = [];
  for (;;) {
    const page = await getCaptureFramesPaginatedFiltered(captureId, frames.length, CAPTURE_PAGE_SIZE, []);
    frames.push(...page.frames);
    if (page.frames.length === 0 || frames.length >= page.total_count) return frames;
  }
}

/**
 * Combined discovery store hook for backward compatibility.
 * Subscribes to all sub-stores and presents a unified interface.
 *
 * For better performance in new code, use the individual sub-stores directly:
 * - useDiscoveryFrameStore for frame data
 * - useDiscoveryUIStore for UI state
 * - useDiscoverySerialStore for serial data
 * - useDiscoveryToolboxStore for analysis
 */
export function useDiscoveryStore<T>(selector: (state: CombinedDiscoveryState) => T): T {
  // Subscribe to all sub-stores
  const frameStore = useDiscoveryFrameStore();
  const uiStore = useDiscoveryUIStore();
  const serialStore = useDiscoverySerialStore();
  const toolboxStore = useDiscoveryToolboxStore();

  // Create wrapper actions that coordinate between stores
  const combinedState: CombinedDiscoveryState = {
    // Frame store state
    frameVersion: frameStore.frameVersion,
    frameInfoMap: frameStore.frameInfoMap,
    selectedFrames: frameStore.selectedFrames,
    seenIds: frameStore.seenIds,
    captureMode: frameStore.captureMode,
    renderFrozen: frameStore.renderFrozen,

    // UI store state
    serialConfig: uiStore.serialConfig,

    // Serial store state
    framingConfig: serialStore.framingConfig,

    // Toolbox store state
    toolbox: toolboxStore.toolbox,
    draft: toolboxStore.draft,

    // Frame store actions (with coordination)
    toggleFrameSelection: (id) => {
      frameStore.toggleFrameSelection(id, uiStore.activeSelectionSetId, uiStore.setSelectionSetDirty);
    },

    // UI store actions
    setSerialConfig: uiStore.setSerialConfig,

    // Serial store actions
    setFramingConfig: serialStore.setFramingConfig,
    acceptFraming: async () => {
      const { useSessionStore } = await import('./sessionStore');
      const { getCaptureFrameInfo } = await import('../api/capture');
      const session = useSessionStore.getState().sessions[uiStore.ioProfile ?? ''];
      const framing = session?.framing;
      // Rust framed the stored bytes into a derived capture, or a reader that frames
      // on the wire wrote into the session's own.
      const captureId = framing ? framing.framed_capture_id : session?.capture?.id;
      const frameCount = framing ? framing.frame_count : session?.frameCount ?? 0;
      if (!captureId || frameCount === 0) return;
      serialStore.acceptFraming();
      try {
        const frameInfoList = await getCaptureFrameInfo(captureId);
        frameStore.setFrameInfoFromCapture(frameInfoList);
        if (framing) frameStore.enableCaptureMode(frameCount);
        tlog.debug(`[discoveryStore] Loaded ${frameInfoList.length} unique frame IDs from capture ${captureId}`);
      } catch (e) {
        tlog.info(`[discoveryStore] Failed to load frame info from capture ${captureId}: ${e}`);
      }
    },
    resetFraming: serialStore.resetFraming,
    applyFrameIdMapping: serialStore.applyFrameIdMapping,
    clearFrameIdMapping: serialStore.clearFrameIdMapping,
    applySourceMapping: serialStore.applySourceMapping,
    clearSourceMapping: serialStore.clearSourceMapping,
    setSerialActiveTab: serialStore.setActiveTab,
    setMinFrameLength: serialStore.setMinFrameLength,

    // Toolbox store actions
    setActiveView: toolboxStore.setActiveView,
    updateMessageOrderOptions: toolboxStore.updateMessageOrderOptions,
    updateChangesOptions: toolboxStore.updateChangesOptions,
    updateChecksumDiscoveryOptions: toolboxStore.updateChecksumDiscoveryOptions,
    clearToolResult: toolboxStore.clearToolResult,

    // Combined runAnalysis that coordinates between stores
    runAnalysis: async (bytesCaptureId) => {
      const { toolbox } = toolboxStore;
      const { selectedFrames, captureMode } = frameStore;
      const { isSerialMode } = serialStore;
      const { useSessionStore } = await import('./sessionStore');
      const session = useSessionStore.getState().sessions[uiStore.ioProfile ?? ''];
      const sessionCaptureId = session?.capture?.id ?? null;
      // Rust frames stored bytes into a derived capture; a reader that frames on the
      // wire wrote into the session's own.
      const serialCaptureId = session?.framing?.framed_capture_id ?? sessionCaptureId;

      if (toolbox.activeView === 'serial-framing') {
        if (!bytesCaptureId) return;
        toolboxStore.setSerialPayloadResults(null);
        // Scored against whatever this session is framing with, its catalogue
        // included, so what the tool reports is what the framer would actually do.
        await toolboxStore.runSerialFramingAnalysis(bytesCaptureId, {
          device_address: serialStore.framingConfig?.deviceAddress,
          validate_crc: serialStore.framingConfig?.validateCrc,
          vendor_functions: serialStore.framingConfig?.vendorFunctions,
          allow_broadcast: serialStore.framingConfig?.allowBroadcast,
          any_function: serialStore.framingConfig?.anyFunction,
        }, uiStore.ioProfile ?? undefined);
        return;
      }

      if (toolbox.activeView === 'serial-payload') {
        toolboxStore.setSerialFramingResults(null);
        if (!serialCaptureId) return;
        toolboxStore.setIsRunning(true);
        let payloadFrames: FrameMessage[] = [];
        try {
          payloadFrames = await fetchCaptureFrames(serialCaptureId);
        } catch (e) {
          tlog.info(`[discoveryStore] Failed to fetch frames from backend buffer: ${e}`);
        }
        if (payloadFrames.length === 0) {
          toolboxStore.setIsRunning(false);
          return;
        }
        await toolboxStore.runSerialPayloadAnalysis(payloadFrames);
        return;
      }

      // A live session analyses its most recent history; a stopped capture, all of it.
      const newest = captureMode.enabled ? undefined : uiStore.maxBuffer;

      if (toolbox.activeView === 'uds-conversations') {
        // Not awaited: the result tab shows its own loading state.
        if (sessionCaptureId) void toolboxStore.runUdsConversations({ captureId: sessionCaptureId, newest });
        return;
      }

      // When the Filtered tab is active, analyse filtered-out IDs instead of selected ones
      const { framesViewActiveTab } = useDiscoveryUIStore.getState();
      const targetKeys = framesViewActiveTab === 'filtered'
        ? new Set([...frameStore.seenIds].filter((fk) => !selectedFrames.has(fk)))
        : selectedFrames;
      // Serial has never filtered by selection: its frames live in a capture of
      // their own, and an empty selection reads all of it.
      const selection = isSerialMode ? [] : groupKeysByProtocol(targetKeys);
      const captureId = isSerialMode ? serialCaptureId : sessionCaptureId;
      // Empty means "nothing selected" here and "every frame" to the backend.
      if (!captureId || (!isSerialMode && selection.length === 0)) return;

      switch (toolbox.activeView) {
        case 'checksum-discovery':
          await toolboxStore.runChecksumDiscoveryAnalysis({ captureId, selection });
          break;
        case 'message-order':
          await toolboxStore.runMessageOrderAnalysis({ captureId, selection, newest });
          break;
        case 'changes':
          await toolboxStore.runChangesAnalysis({ captureId, selection, newest });
          break;
      }
    },
  };

  return selector(combinedState);
}
