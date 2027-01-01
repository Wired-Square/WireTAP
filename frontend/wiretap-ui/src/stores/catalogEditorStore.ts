// ui/src/stores/catalogEditorStore.ts

import { create } from '@wired-square/store/react';
import { tlog } from '../api/settings';
import type { EditMode, TomlNode, ValidationError, HeaderFieldFormat, SlaveOption } from '../apps/catalog/types';
import type { Protocol } from '../types/catalogModel';
import type { UdsTableName } from '../types/catalogEdit';

/** An entry of a `uds` table: the file's (`node` null) or a node's; `key` null for a new one. */
export interface UdsEntryTarget {
  node: string | null;
  table: UdsTableName;
  key: number | null;
}
import type { Catalog, Endianness, FrameChecksum } from '../types/catalogModel';
import type { MetaFields, SerialChecksumFields } from '../types/catalogEdit';
import type { FramingMode } from '../generated/FramingMode';
import type { UnsupportedFormat } from '../generated/UnsupportedFormat';
import { expandableIds, frameSections, nodeKey, treeRows } from '../apps/catalog/tree/treeUtils';
import { narrowTree, searchTree } from '../apps/catalog/tree/searchTree';
import { openCatalog } from '../api/catalog';
import type { CatalogDiff } from '../api/catalog';

/** CAN header field form entry - name + field settings */
export interface CanHeaderFieldEntry {
  name: string;
  mask: string;        // Hex string like "0x000000FF"
  shift?: number;
  format: HeaderFieldFormat;
}

/** Serial header field form entry - name + a mask over header bytes, or a start byte and bytes */
export interface SerialHeaderFieldEntry {
  name: string;
  mask?: number;          // Bitmask over header bytes (e.g., 0xFF00 for first byte of 2-byte header)
  startByte?: number;     // Negative counts from the end
  bytes?: number;
  endianness: "big" | "little";
  format: HeaderFieldFormat;
}

// State types
/**
 * An upstream catalogue update handed to the editor from another panel.
 *
 * Carries the bytes rather than an id so the editor needs no second fetch, and so the
 * diff it shows is exactly what the reviewer saw.
 */
export interface PendingCatalogUpdate {
  /** Absolute path of the local catalogue. */
  path: string;
  /** The local file as it was when reviewed — becomes the diff baseline. */
  localToml: string;
  /** Upstream content — becomes the working buffer. */
  remoteToml: string;
  /** Repository label, for the banner. */
  source: string;
}

/** The sidebar search. */
export interface TreeFind {
  query: string;
  /** The paths that match, in stepping order. */
  matches: string[][];
  currentIndex: number; // Current match index (-1 = none)
  /** The rows left by the search; `null` without one. */
  narrowed: TomlNode[] | null;
  /** What is expanded in `narrowed`, apart from `tree.expandedIds` so that clearing the search brings that back. */
  expandedIds: Set<string>;
}

export interface CatalogEditorState {
  // File state
  file: {
    path: string | null;
    name: string | null;
    decoderDir: string;
    /** Why the text that was opened can't be edited in the form; edits since may have mended it. */
    unsupportedFormat: UnsupportedFormat | null;
  };

  // Content state
  content: {
    toml: string;
    lastSavedToml: string;
    /** Increments on reload to force re-parse even when content unchanged */
    reloadVersion: number;
    /** Rust-computed diff of `toml` vs `lastSavedToml` (drives the unsaved-changes
     *  indicator and the Text-mode diff view). `null` until first computed. */
    diff: CatalogDiff | null;
  };

  // Edit mode
  mode: EditMode;

  // Tree state
  tree: {
    nodes: TomlNode[];
    selectedPath: string[] | null;
    expandedIds: Set<string>;
    /** The buffer as `catalog.parse` served it; `null` while empty or unparseable. */
    catalog: Catalog | null;
  };

  // UI state
  ui: {
    /** Active protocol filter from the badges (null = all protocols). */
    selectedProtocol: Protocol | null;
    availablePeers: string[];
    /** Declared slave nodes (name + address) for the Modbus Slave picker. */
    availableSlaves: SlaveOption[];
    find: TreeFind;
    textFind: {
      isOpen: boolean;
      query: string;
      matchCount: number;
      currentIndex: number; // Current match index (-1 = none)
    };
    treeScrollTop: number;
    dialogs: {
      newCatalog: boolean;
      addNode: boolean;
      editNode: boolean;
      addMuxCase: boolean;
      editMuxCase: boolean;
      deleteCanFrame: boolean;
      deleteSignal: boolean;
      deleteChecksum: boolean;
      editChecksum: boolean;
      deleteGeneric: boolean;
      deleteNode: boolean;
      unsavedChanges: boolean;
      signalEdit: boolean;
      muxEdit: boolean;
      validationErrors: boolean;
      config: boolean; // Unified config dialog (replaces canConfig, serialConfig, modbusConfig)
      tunnelEdit: boolean;
      udsEntryEdit: boolean;
      udsConfigEdit: boolean;
    };
    dialogPayload: {
      idToDelete: string | null;
      nodeToDelete: string | null;
      genericPathToDelete: string[] | null;
      genericLabel: string | null;
      signalToDelete: any | null;
      checksumToDelete: any | null;
      checksumToEdit: any | null;
      currentMuxPath: string[];
      editingSignalIndex: number | null;
      editingCaseMuxPath: string[] | null;
      editingCaseOriginalValue: string | null;
      editingNodeOriginalName: string | null;
      tunnelFrameKey: string | null;
      udsEntryTarget: UdsEntryTarget | null;
    };
  };

  // Form state. The protocol fields are the configuration dialogs' draft, seeded
  // when one opens; a byte order left undefined is not written.
  forms: {
    meta: MetaFields;
    nodeName: string;
    nodeNotes: string;
    /** Modbus-specific: the device (slave) address a node owns. */
    nodeDeviceAddress?: number;
    /** The address the file gives that can't be read, until it is replaced or removed. */
    nodeUnreadableAddress?: string;
    muxCaseValue: string;
    muxCaseNotes: string;
    canDefaultEndianness: Endianness | undefined;
    canDefaultInterval: number | undefined;   // For CAN config - stored in [meta.can]
    canDefaultExtended: boolean | undefined;  // For CAN config - default to 29-bit extended IDs
    canDefaultFd: boolean | undefined;        // For CAN config - default to CAN FD frames
    canFrameIdMask: string;           // For CAN config - hex string like "0x1FFFFF00"
    canHeaderFields: CanHeaderFieldEntry[];  // For CAN config - header fields extracted from CAN ID
    /** Null where the file names no framing WireTAP can read. */
    serialEncoding: FramingMode | null;
    serialByteOrder: Endianness | undefined;
    serialHeaderFields: SerialHeaderFieldEntry[];  // For Serial config - header field masks over header bytes
    serialHeaderLength: number | undefined;  // For Serial config - global header length in bytes
    serialChecksum: SerialChecksumFields | null;  // For Serial config - protocol-level checksum defaults
    modbusDeviceAddress: number;     // For new catalog dialog - stored in [meta.modbus]
    modbusRegisterBase: 0 | 1;       // For new catalog dialog - stored in [meta.modbus]
    modbusDefaultInterval: number | undefined;  // Default poll interval in ms - stored in [meta.modbus]
    modbusDefaultByteOrder: Endianness | undefined;
    modbusDefaultWordOrder: Endianness | undefined;
  };

  // Validation state
  validation: {
    errors: ValidationError[];
    /** No fault, but may be unfinished or unintended. */
    notes: ValidationError[];
    isValid: boolean | null; // null = not validated yet, true = valid, false = invalid
  };

  // Status state
  status: {
    isLoading: boolean;
    isSaving: boolean;
    lastError?: string;
    /** Set when the working buffer was loaded from something other than the file
     * on disk, so the difference shows as an unsaved, diffable change: either a
     * schema upgrade applied on load, or an upstream update pulled in for review.
     * `null` once dismissed, saved, or when neither happened. */
    banner:
      | { kind: "migration"; summary: string[] }
      | { kind: "remoteUpdate"; source: string }
      | null;
  };

  // Actions - File operations
  setDecoderDir: (dir: string) => void;
  openSuccess: (path: string, toml: string, unsupportedFormat?: UnsupportedFormat | null) => void;
  /** Like {@link openSuccess} but the loaded file was upgraded on open: the
   * working buffer is the migrated text while the diff baseline stays the
   * on-disk original, so the upgrade shows as an unsaved, diffable change. */
  openSuccessMigrated: (path: string, originalToml: string, migratedToml: string, summary: string[]) => void;
  /** Like {@link openSuccessMigrated} but the buffer is an upstream update: the
   * remote text loads as the working buffer with the on-disk copy as the diff
   * baseline, so the update is reviewed and saved rather than written behind the
   * user's back. */
  openSuccessRemote: (path: string, localToml: string, remoteToml: string, source: string, unsupportedFormat: UnsupportedFormat | null) => void;
  saveStart: () => void;
  saveSuccess: (toml: string) => void;
  /**
   * The file on disk was rewritten by something other than a save — a publish version
   * bump. Adopt it **only when the buffer is clean**, in which case buffer and disk
   * were identical a moment ago and adopting is the definition of staying clean.
   *
   * Goes through `saveSuccess` rather than `openSuccess`: it has to move `toml` *and*
   * `lastSavedToml` together, and `openSuccess` would wipe the tree selection and
   * expansion for a one-integer change. A no-op when a different catalogue is open.
   */
  adoptOnDiskChange: (filename: string) => Promise<void>;
  saveError: (error: string) => void;
  /** Dismiss the load-time banner. */
  dismissBanner: () => void;

  /**
   * An upstream update handed over from another panel, waiting for the editor to
   * mount and load it. Set by `sendUpdateToCatalogEditor`; the editor consumes it
   * once and clears it.
   */
  pendingRemoteUpdate: PendingCatalogUpdate | null;
  setPendingRemoteUpdate: (update: PendingCatalogUpdate | null) => void;

  // Actions - Content
  setMode: (mode: EditMode) => void;
  setToml: (toml: string) => void;
  /** Cache the Rust-computed diff/dirty result (see {@link CatalogDiff}). */
  setDiff: (diff: CatalogDiff | null) => void;

  // Actions - Validation
  /** Without `isValid`, the errors refuse a draft that never reached the catalogue, so its verdict stands. */
  setValidation: (errors: ValidationError[], isValid?: boolean | null, notes?: ValidationError[]) => void;
  clearValidation: () => void;

  // Actions - Tree
  setTreeData: (data: { nodes: TomlNode[]; catalog: Catalog | null }) => void;
  setSelectedPath: (path: string[] | null) => void;
  toggleExpanded: (id: string) => void;
  resetExpanded: () => void;
  /** Expand every node that has children (skips `meta`, mirroring the renderer). */
  expandAll: () => void;

  // Actions - UI
  setSelectedProtocol: (protocol: Protocol | null) => void;
  setAvailablePeers: (peers: string[]) => void;
  setAvailableSlaves: (slaves: SlaveOption[]) => void;

  // Actions - Scroll
  setTreeScrollTop: (scrollTop: number) => void;

  // Actions - Find (UI mode)
  closeFind: () => void;
  /** Search the tree and select the first match. */
  setFindQuery: (query: string) => void;
  findNext: () => void;
  findPrevious: () => void;

  // Actions - Text Find (text mode)
  openTextFind: () => void;
  closeTextFind: () => void;
  setTextFindQuery: (query: string) => void;
  setTextFindMatchCount: (count: number) => void;
  textFindNext: () => void;
  textFindPrevious: () => void;

  // Actions - Dialogs
  openDialog: (name: keyof CatalogEditorState['ui']['dialogs']) => void;
  closeDialog: (name: keyof CatalogEditorState['ui']['dialogs']) => void;
  setDialogPayload: (payload: Partial<CatalogEditorState['ui']['dialogPayload']>) => void;

  // Actions - Forms
  setMetaForm: (meta: MetaFields) => void;
  /** Seed the configuration draft from `catalog`, or the new-catalogue defaults. */
  seedConfigForms: (catalog: Catalog | null) => void;
  setNodeName: (name: string) => void;
  setNodeNotes: (notes: string) => void;
  /** Also settles an address that couldn't be read, unless `unreadable` gives one. */
  setNodeDeviceAddress: (addr: number | undefined, unreadable?: string) => void;
  setMuxCaseValue: (value: string) => void;
  setMuxCaseNotes: (notes: string) => void;
  setCanDefaultEndianness: (endianness: Endianness | undefined) => void;
  setCanDefaultInterval: (interval: number | undefined) => void;
  setCanDefaultExtended: (extended: boolean | undefined) => void;
  setCanDefaultFd: (fd: boolean | undefined) => void;
  setCanFrameIdMask: (mask: string) => void;
  setCanHeaderFields: (fields: CanHeaderFieldEntry[]) => void;
  setSerialEncoding: (encoding: FramingMode) => void;
  setSerialByteOrder: (byteOrder: Endianness | undefined) => void;
  setSerialHeaderFields: (fields: SerialHeaderFieldEntry[]) => void;
  setSerialHeaderLength: (length: number | undefined) => void;
  setSerialChecksum: (checksum: SerialChecksumFields | null) => void;
  setModbusDeviceAddress: (address: number) => void;
  setModbusRegisterBase: (base: 0 | 1) => void;
  setModbusDefaultInterval: (interval: number | undefined) => void;
  setModbusDefaultByteOrder: (order: Endianness | undefined) => void;
  setModbusDefaultWordOrder: (order: Endianness | undefined) => void;

  // Computed
  hasUnsavedChanges: () => boolean;
}

const hexMask = (mask: number) => `0x${mask.toString(16).toUpperCase()}`;

function serialChecksumFieldsOf(served: FrameChecksum): SerialChecksumFields {
  const { startByte, byteLength, calcStartByte, calcEndByte, xorOut, reflectIn, reflectOut, ...sameNamed } = served;
  return {
    ...sameNamed,
    startByte: startByte,
    byteLength: byteLength,
    calcStartByte: calcStartByte,
    calcEndByte: calcEndByte,
    xorOut: xorOut,
    reflectIn: reflectIn,
    reflectOut: reflectOut,
  };
}

function configForms(catalog: Catalog | null) {
  const can = catalog?.can;
  const serial = catalog?.serial;
  const modbus = catalog?.modbus;
  return {
    canDefaultEndianness: can?.defaultByteOrder ?? undefined,
    canDefaultInterval: can?.defaultInterval ?? undefined,
    canDefaultExtended: can?.defaultExtended ?? undefined,
    canDefaultFd: can?.defaultFd ?? undefined,
    canFrameIdMask: can?.frameIdMask == null ? '' : hexMask(can.frameIdMask),
    canHeaderFields: Object.entries(can?.fields ?? {}).map(([name, f]): CanHeaderFieldEntry => ({
      name,
      mask: hexMask(f.mask ?? 0),
      shift: f.shift ?? undefined,
      format: (f.format ?? 'hex') as HeaderFieldFormat,
    })),
    serialEncoding: serial ? serial.encoding ?? null : 'slip',
    serialByteOrder: serial?.byteOrder ?? undefined,
    serialHeaderFields: Object.entries(serial?.fields ?? {}).map(([name, f]): SerialHeaderFieldEntry => ({
      name,
      mask: f.mask ?? undefined,
      startByte: f.startByte ?? undefined,
      bytes: f.bytes ?? undefined,
      endianness: f.endianness ?? 'big',
      format: (f.format ?? 'hex') as HeaderFieldFormat,
    })),
    serialHeaderLength: serial?.headerLength ?? undefined,
    serialChecksum: serial?.checksum ? serialChecksumFieldsOf(serial.checksum) : null,
    modbusDeviceAddress: modbus?.deviceAddress ?? 1,
    modbusRegisterBase: (modbus?.registerBase ?? 0) as 0 | 1,
    modbusDefaultInterval: modbus?.defaultInterval ?? undefined,
    modbusDefaultByteOrder: modbus?.defaultByteOrder ?? undefined,
    modbusDefaultWordOrder: modbus?.defaultWordOrder ?? undefined,
  };
}

const initialDialogs = {
  newCatalog: false,
  addNode: false,
  editNode: false,
  addMuxCase: false,
  editMuxCase: false,
  deleteCanFrame: false,
  deleteSignal: false,
  deleteChecksum: false,
  editChecksum: false,
  deleteGeneric: false,
  deleteNode: false,
  unsavedChanges: false,
  signalEdit: false,
  muxEdit: false,
  validationErrors: false,
  config: false, // Unified config dialog
  tunnelEdit: false,
  udsEntryEdit: false,
  udsConfigEdit: false,
};

const initialDialogPayload = {
  idToDelete: null,
  nodeToDelete: null,
  genericPathToDelete: null,
  genericLabel: null,
  signalToDelete: null,
  checksumToDelete: null,
  checksumToEdit: null,
  currentMuxPath: [],
  editingSignalIndex: null,
  editingCaseMuxPath: null,
  editingCaseOriginalValue: null,
  editingNodeOriginalName: null,
  tunnelFrameKey: null,
  udsEntryTarget: null,
};

const noFind: TreeFind = { query: '', matches: [], currentIndex: -1, narrowed: null, expandedIds: new Set<string>() };

function findIn(nodes: TomlNode[], protocol: Protocol | null, query: string): TreeFind {
  if (!query.trim()) return { ...noFind, query };
  const rows = treeRows(nodes, protocol);
  const matches = searchTree(rows, query);
  const narrowed = narrowTree(rows, matches);
  return { query, matches, currentIndex: matches.length > 0 ? 0 : -1, narrowed, expandedIds: expandableIds(narrowed) };
}

/** The same search over a changed tree or filter, staying on the match it was on. */
function findAgain(find: TreeFind, nodes: TomlNode[], protocol: Protocol | null): TreeFind {
  const next = findIn(nodes, protocol, find.query);
  const current = find.matches[find.currentIndex]?.join('.');
  const index = next.matches.findIndex((path) => path.join('.') === current);
  return index < 0 ? next : { ...next, currentIndex: index };
}

function stepFind({ tree, ui }: CatalogEditorState, step: 1 | -1): Partial<CatalogEditorState> {
  const { matches, currentIndex, expandedIds } = ui.find;
  if (matches.length === 0) return {};
  const index = (currentIndex + step + matches.length) % matches.length;
  const path = matches[index];
  const ancestors = path.slice(1).map((_, i) => path.slice(0, i + 1).join('.'));
  return {
    tree: { ...tree, selectedPath: path },
    ui: { ...ui, find: { ...ui.find, currentIndex: index, expandedIds: new Set([...expandedIds, ...ancestors]) } },
  };
}

function withExpanded(
  { tree, ui }: CatalogEditorState,
  update: (ids: Set<string>, nodes: TomlNode[]) => Set<string>,
): Partial<CatalogEditorState> {
  const { find } = ui;
  return find.narrowed
    ? { ui: { ...ui, find: { ...find, expandedIds: update(find.expandedIds, find.narrowed) } } }
    : { tree: { ...tree, expandedIds: update(tree.expandedIds, tree.nodes) } };
}

/** A file opens with its frames listed when they are all of one protocol. */
function expandedOnOpen(nodes: TomlNode[]): Set<string> {
  const sections = frameSections(nodes);
  return new Set(sections.length === 1 ? sections.map(nodeKey) : []);
}

export const useCatalogEditorStore = create<CatalogEditorState>((set, get) => ({
  // Initial state
  file: { path: null, name: null, decoderDir: '', unsupportedFormat: null },
  content: { toml: '', lastSavedToml: '', reloadVersion: 0, diff: null },
  mode: 'ui',

  tree: {
    nodes: [],
    selectedPath: null,
    expandedIds: new Set<string>(),
    catalog: null,
  },

  ui: {
    selectedProtocol: null,
    availablePeers: [],
    availableSlaves: [],
    find: noFind,
    textFind: {
      isOpen: false,
      query: '',
      matchCount: 0,
      currentIndex: -1,
    },
    treeScrollTop: 0,
    dialogs: { ...initialDialogs },
    dialogPayload: { ...initialDialogPayload },
  },

  forms: {
    meta: {
      name: '',
      version: 1,
    },
    nodeName: '',
    nodeNotes: '',
    nodeDeviceAddress: undefined,
    muxCaseValue: '',
    muxCaseNotes: '',
    ...configForms(null),
  },

  validation: { errors: [], notes: [], isValid: null },
  status: { isLoading: false, isSaving: false, banner: null },
  pendingRemoteUpdate: null,

  // File operations
  setDecoderDir: (dir) =>
    set((state) => ({ file: { ...state.file, decoderDir: dir } })),

  openSuccess: (path, toml, unsupportedFormat = null) => {
    const name = path.split('/').pop() ?? null;
    const newReloadVersion = get().content.reloadVersion + 1;
    set({
      file: { ...get().file, path, name, unsupportedFormat },
      content: { toml, lastSavedToml: toml, reloadVersion: newReloadVersion, diff: null },
      tree: {
        nodes: [],
        selectedPath: null,
        expandedIds: new Set<string>(),
        catalog: null,
      },
      ui: {
        ...get().ui,
        selectedProtocol: null,
        availablePeers: [],
        availableSlaves: [],
        find: noFind,
        dialogs: { ...initialDialogs },
        dialogPayload: { ...initialDialogPayload },
      },
      validation: { errors: [], notes: [], isValid: null },
      status: { ...get().status, isLoading: false, lastError: undefined, banner: null },
    });
  },

  openSuccessMigrated: (path, originalToml, migratedToml, summary) => {
    // Reuse the full open reset (working buffer = migrated text), then peg the
    // diff baseline to the on-disk original and raise the migration banner. The
    // buffer now differs from the baseline, so the diff/dirty indicators light up.
    get().openSuccess(path, migratedToml);
    set((state) => ({
      content: { ...state.content, lastSavedToml: originalToml },
      status: { ...state.status, banner: { kind: "migration", summary } },
    }));
  },

  openSuccessRemote: (path, localToml, remoteToml, source, unsupportedFormat) => {
    // Same buffer-vs-baseline trick as a migration: the remote text is what you
    // are reviewing, the on-disk copy is what it is being compared against, and
    // nothing touches disk until Save.
    get().openSuccess(path, remoteToml, unsupportedFormat);
    set((state) => ({
      content: { ...state.content, lastSavedToml: localToml },
      status: { ...state.status, banner: { kind: "remoteUpdate", source } },
    }));
  },

  dismissBanner: () =>
    set((state) => ({ status: { ...state.status, banner: null } })),

  setPendingRemoteUpdate: (pendingRemoteUpdate) => set({ pendingRemoteUpdate }),

  saveStart: () =>
    set((state) => ({
      status: { ...state.status, isSaving: true, lastError: undefined },
    })),

  saveSuccess: (toml) =>
    set((state) => ({
      content: { ...state.content, toml, lastSavedToml: toml, diff: null },
      status: { ...state.status, isSaving: false, banner: null },
    })),

  adoptOnDiskChange: async (filename) => {
    const { file, hasUnsavedChanges, saveSuccess } = get();
    if (file.path?.split(/[/\\]/).pop() !== filename) return;
    // A dirty buffer is the user's work and is never touched. The push dialog already
    // refuses to bump in that case, so reaching here dirty means the file changed for
    // some other reason — and there is no merge to make, deliberately.
    if (hasUnsavedChanges()) return;
    try {
      const toml = await openCatalog(file.path);
      // Re-checked after the await: an edit landing mid-read would otherwise be
      // overwritten by bytes that predate it.
      if (get().hasUnsavedChanges()) return;
      saveSuccess(toml);
    } catch (error) {
      // Nothing to recover: the buffer still holds what it held, which is what was on
      // disk a moment ago. The next open picks up the new bytes.
      tlog.info(`[catalogEditorStore] could not adopt ${filename} from disk: ${error}`);
    }
  },

  saveError: (error) =>
    set((state) => ({
      status: { ...state.status, isSaving: false, lastError: error },
    })),

  // Content actions
  setMode: (mode) => set({ mode }),

  setToml: (toml) =>
    // Invalidate the cached diff; the editor recomputes it from Rust (debounced),
    // so the dirty indicator falls back to a string compare for the brief gap.
    set((state) => ({ content: { ...state.content, toml, diff: null } })),

  setDiff: (diff) =>
    set((state) => ({ content: { ...state.content, diff } })),

  // Validation actions
  setValidation: (errors, isValid, notes = []) => set((state) => ({
    validation: { errors, notes, isValid: isValid === undefined ? state.validation.isValid : isValid },
  })),

  clearValidation: () => set({ validation: { errors: [], notes: [], isValid: null } }),

  // Tree actions
  setTreeData: ({ nodes, catalog }) =>
    set(({ tree, ui }) => {
      const opening = !tree.catalog && tree.expandedIds.size === 0;
      return {
        tree: { ...tree, nodes, catalog, expandedIds: opening ? expandedOnOpen(nodes) : tree.expandedIds },
        ui: { ...ui, find: findAgain(ui.find, nodes, ui.selectedProtocol) },
      };
    }),

  setSelectedPath: (path) =>
    set((state) => ({ tree: { ...state.tree, selectedPath: path } })),

  toggleExpanded: (id) =>
    set((state) =>
      withExpanded(state, (ids) => {
        const next = new Set(ids);
        if (!next.delete(id)) next.add(id);
        return next;
      }),
    ),

  resetExpanded: () => set((state) => withExpanded(state, () => new Set<string>())),

  expandAll: () => set((state) => withExpanded(state, (_, nodes) => expandableIds(nodes))),

  // UI actions
  setSelectedProtocol: (protocol) =>
    set(({ tree, ui }) => ({
      ui: { ...ui, selectedProtocol: protocol, find: findAgain(ui.find, tree.nodes, protocol) },
    })),

  setAvailablePeers: (peers) =>
    set((state) => ({ ui: { ...state.ui, availablePeers: peers } })),

  setAvailableSlaves: (slaves) =>
    set((state) => ({ ui: { ...state.ui, availableSlaves: slaves } })),

  // Scroll actions
  setTreeScrollTop: (scrollTop) =>
    set((state) => ({ ui: { ...state.ui, treeScrollTop: scrollTop } })),

  // Find actions
  closeFind: () => set((state) => ({ ui: { ...state.ui, find: noFind } })),

  setFindQuery: (query) =>
    set(({ tree, ui }) => {
      const find = findIn(tree.nodes, ui.selectedProtocol, query);
      return { ui: { ...ui, find }, tree: { ...tree, selectedPath: find.matches[0] ?? tree.selectedPath } };
    }),

  findNext: () => set((state) => stepFind(state, 1)),

  findPrevious: () => set((state) => stepFind(state, -1)),

  // Text Find actions (text mode)
  openTextFind: () =>
    set((state) => ({
      ui: { ...state.ui, textFind: { ...state.ui.textFind, isOpen: true } },
    })),

  closeTextFind: () =>
    set((state) => ({
      ui: {
        ...state.ui,
        textFind: { isOpen: false, query: '', matchCount: 0, currentIndex: -1 },
      },
    })),

  setTextFindQuery: (query) =>
    set((state) => ({
      ui: {
        ...state.ui,
        textFind: { ...state.ui.textFind, query, currentIndex: -1 },
      },
    })),

  setTextFindMatchCount: (matchCount) =>
    set((state) => ({
      ui: {
        ...state.ui,
        // Don't auto-navigate - keep currentIndex at -1 until user explicitly navigates
        textFind: { ...state.ui.textFind, matchCount, currentIndex: -1 },
      },
    })),

  textFindNext: () => {
    const { ui } = get();
    const { matchCount, currentIndex } = ui.textFind;
    if (matchCount === 0) return;
    // If currentIndex is -1 (no navigation yet), start at 0; otherwise go to next
    const nextIndex = currentIndex < 0 ? 0 : (currentIndex + 1) % matchCount;
    set({
      ui: { ...ui, textFind: { ...ui.textFind, currentIndex: nextIndex } },
    });
  },

  textFindPrevious: () => {
    const { ui } = get();
    const { matchCount, currentIndex } = ui.textFind;
    if (matchCount === 0) return;
    // If currentIndex is -1 (no navigation yet), start at last match; otherwise go to previous
    const prevIndex = currentIndex < 0 ? matchCount - 1 : (currentIndex <= 0 ? matchCount - 1 : currentIndex - 1);
    set({
      ui: { ...ui, textFind: { ...ui.textFind, currentIndex: prevIndex } },
    });
  },

  // Dialog actions
  openDialog: (name) =>
    set((state) => ({
      ui: { ...state.ui, dialogs: { ...state.ui.dialogs, [name]: true } },
    })),

  closeDialog: (name) =>
    set((state) => ({
      ui: { ...state.ui, dialogs: { ...state.ui.dialogs, [name]: false } },
    })),

  setDialogPayload: (payload) =>
    set((state) => ({
      ui: {
        ...state.ui,
        dialogPayload: { ...state.ui.dialogPayload, ...payload },
      },
    })),

  // Form actions
  setMetaForm: (meta) =>
    set((state) => ({ forms: { ...state.forms, meta } })),

  seedConfigForms: (catalog) =>
    set((state) => ({ forms: { ...state.forms, ...configForms(catalog) } })),

  setNodeName: (nodeName) =>
    set((state) => ({ forms: { ...state.forms, nodeName } })),

  setNodeNotes: (nodeNotes) =>
    set((state) => ({ forms: { ...state.forms, nodeNotes } })),

  setNodeDeviceAddress: (nodeDeviceAddress, nodeUnreadableAddress) =>
    set((state) => ({ forms: { ...state.forms, nodeDeviceAddress, nodeUnreadableAddress } })),

  setMuxCaseValue: (muxCaseValue) =>
    set((state) => ({ forms: { ...state.forms, muxCaseValue } })),

  setMuxCaseNotes: (muxCaseNotes) =>
    set((state) => ({ forms: { ...state.forms, muxCaseNotes } })),

  setCanDefaultEndianness: (canDefaultEndianness) =>
    set((state) => ({ forms: { ...state.forms, canDefaultEndianness } })),

  setCanDefaultInterval: (canDefaultInterval) =>
    set((state) => ({ forms: { ...state.forms, canDefaultInterval } })),

  setCanDefaultExtended: (canDefaultExtended) =>
    set((state) => ({ forms: { ...state.forms, canDefaultExtended } })),

  setCanDefaultFd: (canDefaultFd) =>
    set((state) => ({ forms: { ...state.forms, canDefaultFd } })),

  setCanFrameIdMask: (canFrameIdMask) =>
    set((state) => ({ forms: { ...state.forms, canFrameIdMask } })),

  setCanHeaderFields: (canHeaderFields) =>
    set((state) => ({ forms: { ...state.forms, canHeaderFields } })),

  setSerialEncoding: (serialEncoding) =>
    set((state) => ({ forms: { ...state.forms, serialEncoding } })),

  setSerialByteOrder: (serialByteOrder) =>
    set((state) => ({ forms: { ...state.forms, serialByteOrder } })),

  setSerialHeaderFields: (serialHeaderFields) =>
    set((state) => ({ forms: { ...state.forms, serialHeaderFields } })),

  setSerialHeaderLength: (serialHeaderLength) =>
    set((state) => ({ forms: { ...state.forms, serialHeaderLength } })),

  setSerialChecksum: (serialChecksum) =>
    set((state) => ({ forms: { ...state.forms, serialChecksum } })),

  setModbusDeviceAddress: (modbusDeviceAddress) =>
    set((state) => ({ forms: { ...state.forms, modbusDeviceAddress } })),

  setModbusRegisterBase: (modbusRegisterBase) =>
    set((state) => ({ forms: { ...state.forms, modbusRegisterBase } })),

  setModbusDefaultInterval: (modbusDefaultInterval) =>
    set((state) => ({ forms: { ...state.forms, modbusDefaultInterval } })),

  setModbusDefaultByteOrder: (modbusDefaultByteOrder) =>
    set((state) => ({ forms: { ...state.forms, modbusDefaultByteOrder } })),

  setModbusDefaultWordOrder: (modbusDefaultWordOrder) =>
    set((state) => ({ forms: { ...state.forms, modbusDefaultWordOrder } })),

  // Computed
  hasUnsavedChanges: () => {
    const { content } = get();
    // Prefer the Rust-computed diff; fall back to a string compare until it lands.
    if (content.diff) return content.diff.dirty;
    return content.toml !== content.lastSavedToml && content.lastSavedToml !== '';
  },
}));
