// ui/src/apps/dashboard/Dashboard.tsx

import { useEffect, useState, useCallback, useMemo, useRef } from "react";
import { useTranslation } from "react-i18next";
import { useSettings } from "../../hooks/useSettings";
import { useAllIOProfiles } from "../../hooks/useAllIOProfiles";
import { withFrameIdFormat } from "../../hooks/useFrameIdFormat";
import { useDashboardStore, signalKey } from "../../stores/dashboardStore";
import { useIOSessionManager } from "../../hooks/useIOSessionManager";
import { useMenuSessionControl } from "../../hooks/useMenuSessionControl";
import { useSessionCatalog } from "../../hooks/useSessionCatalog";
import { useIOSourcePickerHandlers } from "../../hooks/useIOSourcePickerHandlers";
import { useSessionStore } from "../../stores/sessionStore";
import { useSettingsStore } from "../settings/stores/settingsStore";
import { useCatalogList } from "../../hooks/useCatalogList";
import { mergeSerialConfig } from "../../utils/sessionConfigMerge";
import { buildCatalogPath } from "../../utils/catalogUtils";
import { tlog } from "../../api/settings";
import { UI_UPDATE_INTERVAL_MS } from "../../constants";
import { catalogFilenameFromPath } from "../../utils/dashboardLayouts";
import { onStoreChanged } from "../../api/store";
import AppLayout from "../../components/AppLayout";
import DashboardTopBar from "./views/DashboardTopBar";
import DashboardGrid from "./views/DashboardGrid";
import CodeView from "../../components/CodeView";
import CatalogErrorNotice from "../../components/CatalogErrorNotice";
import OldReadsNotice from "../../components/OldReadsNotice";
import CatalogPickerDialog from "../../dialogs/catalog-picker";
import IoSourcePickerDialog from "../../dialogs/IoSourcePickerDialog";
import SignalPickerDialog from "./dialogs/SignalPickerDialog";
import PanelConfigDialog from "./dialogs/PanelConfigDialog";
import CandidateSignalsDialog from "./dialogs/CandidateSignalsDialog";
import HypothesisExplorerDialog from "./dialogs/HypothesisExplorerDialog";
import DecoderConflictDialog, { type DecoderConflictOption } from "../../dialogs/DecoderConflictDialog";
import { useDialogManager } from "../../hooks/useDialogManager";
import type { AdhocSignalsMsg, DecodedSignalsEntry } from "../../services/wsProtocol";
import { clearAdhocSignals, setAdhocSignals } from "../../api/adhoc";
import { clearHistory } from "../../api/dashboardHistory";
import { adhocWatch } from "./utils/adhocWatch";
import { wsTransport } from "../../services/wsTransport";

function DashboardInner() {
  const { t } = useTranslation("dashboard");
  const { settings } = useSettings();
  // Saved devices plus any created ad-hoc in the source picker.
  const allIOProfiles = useAllIOProfiles();
  const catalogs = useCatalogList();

  // Dialog to configure which panel
  const [configuringPanelId, setConfiguringPanelId] = useState<string | null>(null);

  // Replace signal mode
  const [replacingSignalIndex, setReplacingSignalIndex] = useState<number | null>(null);
  const [instrumentsMode, setInstrumentsMode] = useState(false);

  // Raw view mode
  const [rawViewMode, setRawViewMode] = useState(false);
  const [rawViewContent, setRawViewContent] = useState("");

  const dialogs = useDialogManager([
    'ioSessionPicker',
    'catalogPicker',
    'signalPicker',
    'panelConfig',
    'candidateSignals',
    'hypothesisExplorer',
    'decoderConflict',
  ] as const);
  const [decoderConflictOptions, setDecoderConflictOptions] = useState<DecoderConflictOption[]>([]);

  // Store selectors
  const catalogPath = useDashboardStore((s) => s.catalogPath);
  const ioProfile = useDashboardStore((s) => s.ioProfile);

  // Store actions
  const initFromSettings = useDashboardStore((s) => s.initFromSettings);
  const setIoProfile = useDashboardStore((s) => s.setIoProfile);
  const loadCatalog = useDashboardStore((s) => s.loadCatalog);
  const loadCatalogForSession = useDashboardStore((s) => s.loadCatalogForSession);
  const setCatalogPath = useDashboardStore((s) => s.setCatalogPath);
  const clearData = useDashboardStore((s) => s.clearData);
  const setPlaybackSpeed = useDashboardStore((s) => s.setPlaybackSpeed);

  // Layout persistence
  const savedLayouts = useDashboardStore((s) => s.savedLayouts);
  const saveCurrentLayout = useDashboardStore((s) => s.saveCurrentLayout);
  const loadLayout = useDashboardStore((s) => s.loadLayout);
  const deleteSavedLayout = useDashboardStore((s) => s.deleteSavedLayout);
  const loadSavedLayouts = useDashboardStore((s) => s.loadSavedLayouts);

  const decoderDir = settings?.decoder_dir ?? "";

  // ── Raw view toggle ──
  const handleToggleRawView = useCallback(() => {
    if (!rawViewMode) {
      // Entering raw view: merge panels + layout into a single flat array per panel
      const { panels, layout } = useDashboardStore.getState();
      const layoutMap = new Map(layout.map((l) => [l.i, l]));
      const merged = panels.map((p) => {
        const li = layoutMap.get(p.id);
        return {
          ...p,
          x: li?.x ?? 0,
          y: li?.y ?? 0,
          w: li?.w ?? 6,
          h: li?.h ?? 3,
        };
      });
      setRawViewContent(JSON.stringify({ panels: merged }, null, 2));
    } else {
      // Leaving raw view: split flat panels back into panels + layout
      try {
        const parsed = JSON.parse(rawViewContent);
        if (Array.isArray(parsed.panels)) {
          const panels = parsed.panels.map(({ x, y, w, h, ...rest }: Record<string, unknown>) => rest);
          const layout = parsed.panels.map((p: Record<string, unknown>) => ({
            i: p.id as string,
            x: (p.x as number) ?? 0,
            y: (p.y as number) ?? 0,
            w: (p.w as number) ?? 6,
            h: (p.h as number) ?? 3,
          }));
          loadLayout({
            id: 'import',
            name: t('import.defaultName'),
            catalogFilename: catalogFilenameFromPath(catalogPath),
            panels,
            layout,
            createdAt: Date.now(),
            updatedAt: Date.now(),
          });
        }
      } catch {
        // Invalid JSON — discard and exit raw view
      }
    }
    setRawViewMode(!rawViewMode);
  }, [rawViewMode, rawViewContent, catalogPath, loadLayout, t]);

  // ── Delivery batching ──
  // Rust holds each signal's history and the panels read it; what arrives here is
  // only each signal's newest value, for the instruments, and the cue to re-read.
  const autoImportRef = useRef(false);
  const pendingLatestRef = useRef(new Map<string, number>());
  const pendingDisplaysRef = useRef(new Map<string, string>());
  const flushScheduledRef = useRef(false);

  const flushPendingValues = useCallback(() => {
    flushScheduledRef.current = false;
    const values = pendingLatestRef.current;
    const displays = pendingDisplaysRef.current;
    pendingLatestRef.current = new Map();
    pendingDisplaysRef.current = new Map();
    useDashboardStore.getState().setLatest(values, displays);
  }, []);

  const scheduleFlush = useCallback(() => {
    if (!flushScheduledRef.current && pendingLatestRef.current.size > 0) {
      flushScheduledRef.current = true;
      setTimeout(flushPendingValues, UI_UPDATE_INTERVAL_MS);
    }
  }, [flushPendingValues]);

  // Ad-hoc signals, seen frame ids and heatmap counts, decoded in Rust for this window.
  const handleAdhocSignals = useCallback((msg: AdhocSignalsMsg) => {
    const store = useDashboardStore.getState();
    for (const id of msg.frameIds) store.recordFrameId(id);
    for (const v of msg.values) pendingLatestRef.current.set(signalKey(v.frameId, v.name), v.value);
    store.setBitToggles(msg.toggles);
    scheduleFlush();
  }, [scheduleFlush]);

  // Catalogue-decoded signals; a backlog is the history Rust has just rebuilt.
  const handleDecoded = useCallback((decoded: DecodedSignalsEntry[]) => {
    const store = useDashboardStore.getState();
    for (const msg of decoded) {
      if ("kind" in msg) continue;
      store.recordFrameId(msg.maskedFrameId);
      for (const s of msg.signals) {
        const key = signalKey(msg.maskedFrameId, s.name);
        if (s.scaled !== null) pendingLatestRef.current.set(key, s.scaled);
        pendingDisplaysRef.current.set(key, s.display);
      }
    }
    scheduleFlush();
  }, [scheduleFlush]);

  // The history and heatmap counts are the session's, so a clear reaches every window on it.
  const sessionIdRef = useRef<string | null>(null);
  const clearAll = useCallback(() => {
    clearData();
    if (sessionIdRef.current) clearHistory(sessionIdRef.current).catch(() => {});
  }, [clearData]);

  const handleError = useCallback((error: string) => {
    console.error("Dashboard stream error:", error);
  }, []);

  // ── Session manager ──
  const manager = useIOSessionManager({
    appName: "dashboard",
    ioProfiles: allIOProfiles,
    store: { ioProfile, setIoProfile },
    defaultSourceId: settings?.default_read_profile,
    onDecoded: handleDecoded,
    onAdhocSignals: handleAdhocSignals,
    onError: handleError,
    setPlaybackSpeed: setPlaybackSpeed as (speed: number) => void,
    onBeforeWatch: clearAll,
    onBeforeMultiWatch: clearAll,
    reopenLastCapture: true,
  });

  const {
    // Session
    session,
    // Profile
    ioProfileName,
    sourceProfileId,
    // Multi-bus state
    multiBusProfiles,
    // Derived state
    isStreaming,
    isPaused,
    isStopped,
    sessionReady,
    capabilities,
    joinerCount,
    handleLeave,
    resumeWithNewCapture,
    // Watch state
    watchFrameCount,
    watchUniqueFrameCount,
    stopWatch,
    handleDestroy,
    selectProfile,
    watchSource,
  } = manager;

  const { sessionId, state: readerState } = session;
  useEffect(() => {
    sessionIdRef.current = sessionId;
    useDashboardStore.getState().setSessionId(sessionId);
  }, [sessionId]);

  // What the panels chart, registered with Rust for this window and session.
  const panels = useDashboardStore((s) => s.panels);
  const candidateRegistry = useDashboardStore((s) => s.candidateRegistry);
  const watch = useMemo(() => JSON.stringify(adhocWatch(panels, candidateRegistry)), [panels, candidateRegistry]);
  useEffect(() => {
    if (!sessionId) return;
    return () => { clearAdhocSignals(sessionId).catch(() => {}); };
  }, [sessionId]);
  useEffect(() => {
    if (!sessionId) return;
    const { signals, heatmaps } = JSON.parse(watch);
    const send = () => {
      setAdhocSignals(sessionId, signals, heatmaps).catch((e) => tlog.info(`[Dashboard] ad-hoc signals not set: ${e}`));
    };
    send();
    return wsTransport.onReconnect(send);
  }, [sessionId, watch]);

  // Subscribe to session's catalogPath. Returns undefined when session doesn't exist
  // in the store yet, null when it exists with no decoder, or a string path.
  const sessionCatalogPath = useSessionStore((s) => {
    if (!sessionId) return undefined;
    const sess = s.sessions[sessionId];
    if (!sess) return undefined;
    return sess.catalogPath;
  });

  // Catalogue load/attach (mirror session path + load once per selection,
  // binding Rust decode when a session exists). Auto-detaches on unsubscribe.
  const catalogError = useSessionCatalog({
    label: "Dashboard",
    sessionId,
    catalogPath,
    sessionCatalogPath,
    loadCatalog,
    loadCatalogForSession,
    setCatalogPath,
  });

  // Auto-set session decoder from source profiles' preferred_catalog when a new session
  // starts. Fires when sessionCatalogPath transitions from undefined to null.
  useEffect(() => {
    if (sessionCatalogPath !== null) return;
    if (!sessionId) return;
    // Gate until settings resolve — decoderDir is "" before then, which makes
    // buildCatalogPath() emit a bare filename and the attach fails. decoderDir is in the
    // deps below, so this re-runs once settings arrive.
    if (!decoderDir) return;

    const profiles = useSettingsStore.getState().ioProfiles.profiles;
    const profileIds = multiBusProfiles.length > 0
      ? multiBusProfiles : sourceProfileId ? [sourceProfileId] : [];
    const preferredCatalogs = [...new Set(
      profileIds.map(id => profiles.find(p => p.id === id)?.preferred_catalog).filter(Boolean)
    )] as string[];

    if (preferredCatalogs.length === 1) {
      // Set the session decoder; the load/attach effect parses + binds it.
      const path = buildCatalogPath(preferredCatalogs[0], decoderDir);
      tlog.debug(`[Dashboard] preferred decoder → ${path}`);
      useSessionStore.getState().setSessionCatalogPath(sessionId, path);
    } else if (preferredCatalogs.length > 1) {
      tlog.debug(`[Dashboard] multiple preferred decoders: ${preferredCatalogs.join(", ")}`);
      const options: DecoderConflictOption[] = preferredCatalogs.map(filename => ({
        filename,
        profileNames: profileIds
          .filter(id => profiles.find(p => p.id === id)?.preferred_catalog === filename)
          .map(id => profiles.find(p => p.id === id)?.name ?? id),
      }));
      setDecoderConflictOptions(options);
      dialogs.decoderConflict.open();
    } else if (catalogPath) {
      tlog.debug(`[Dashboard] carrying over local decoder to session → ${catalogPath}`);
      useSessionStore.getState().setSessionCatalogPath(sessionId, catalogPath);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sessionCatalogPath, sessionId, multiBusProfiles, sourceProfileId, decoderDir]);

  // Centralised IO picker handlers
  const ioPickerProps = useIOSourcePickerHandlers({
    manager,
    closeDialog: () => dialogs.ioSessionPicker.close(),
    mergeOptions: (options) => mergeSerialConfig(useDashboardStore.getState().serialConfig, options),
  });

  // ── Menu session control ──
  useMenuSessionControl({
    panelId: "dashboard",
    sessionState: {
      profileName: ioProfileName ?? null,
      isStreaming,
      isPaused,
      capabilities,
      joinerCount,
    },
    callbacks: {
      onPlay: () => {
        if (isPaused) {
          session.resume();
        } else if (isStopped && sessionReady) {
          session.start();
        }
      },
      onPause: () => {
        if (isStreaming && !isPaused) session.pause();
      },
      onStop: () => {
        if (isStreaming && !isPaused) session.pause();
      },
      onStopAll: () => {
        if (isStreaming) stopWatch();
      },
      onClear: clearAll,
      onPicker: () => dialogs.ioSessionPicker.open(),
      onImportFromFile: () => { autoImportRef.current = true; dialogs.ioSessionPicker.open(); },
    },
  });

  // ── Initialise from settings ──
  useEffect(() => {
    if (settings) initFromSettings(settings.decoder_dir);
  }, [settings, initFromSettings]);

  // Catalogue list comes from useCatalogList (backend-owned, pushed live).
  // Load saved layouts on mount.
  useEffect(() => {
    loadSavedLayouts();
  }, [loadSavedLayouts]);

  // Reload saved layouts when they change from other panels
  useEffect(() => {
    const promise = onStoreChanged((event) => {
      if (event.key === 'graph.layouts') loadSavedLayouts();
    });
    return () => { promise.then((unlisten) => unlisten()); };
  }, [loadSavedLayouts]);

  // ── Dialog handlers ──
  // Set the catalogue path; the load/attach effect parses + binds it once.
  const handleCatalogChange = useCallback((path: string) => {
    if (sessionId) useSessionStore.getState().setSessionCatalogPath(sessionId, path);
    else setCatalogPath(path);
  }, [sessionId, setCatalogPath]);

  const openPanelConfig = useCallback((panelId: string) => {
    setConfiguringPanelId(panelId);
    dialogs.panelConfig.open();
  }, [dialogs.panelConfig]);

  const handleAddSignals = useCallback((panelId: string) => {
    setConfiguringPanelId(panelId);
    setReplacingSignalIndex(null);
    dialogs.panelConfig.close();
    dialogs.signalPicker.open();
  }, [dialogs]);

  const handleReplaceSignal = useCallback((panelId: string, signalIndex: number) => {
    setConfiguringPanelId(panelId);
    setReplacingSignalIndex(signalIndex);
    dialogs.panelConfig.close();
    dialogs.signalPicker.open();
  }, [dialogs]);

  const handleOpenInstruments = useCallback(() => {
    setConfiguringPanelId(null);
    setReplacingSignalIndex(null);
    setInstrumentsMode(true);
    dialogs.signalPicker.open();
  }, [dialogs]);

  return (
    <AppLayout
      topBar={
        <>
          <DashboardTopBar
            ioProfile={ioProfile}
            ioProfiles={allIOProfiles}
            multiBusProfiles={sessionId ? multiBusProfiles : []}
            defaultReadProfileId={settings?.default_read_profile}
            sessionId={sessionId}
            ioState={readerState}
            isStreaming={isStreaming}
            isPaused={isPaused}
            isStopped={isStopped}
            onPlay={resumeWithNewCapture}
            onLeave={handleLeave}
            onStop={isStreaming ? stopWatch : undefined}
            onDestroy={handleDestroy}
            onOpenIoSessionPicker={() => dialogs.ioSessionPicker.open()}
            catalogs={catalogs}
            catalogPath={catalogPath}
            onOpenCatalogPicker={() => dialogs.catalogPicker.open()}
            watchFrameCount={watchFrameCount}
            watchUniqueFrameCount={watchUniqueFrameCount}
            savedLayouts={savedLayouts}
            onSaveLayout={saveCurrentLayout}
            onLoadLayout={loadLayout}
            onDeleteLayout={deleteSavedLayout}
            catalogFilename={catalogFilenameFromPath(catalogPath)}
            rawViewMode={rawViewMode}
            onToggleRawView={handleToggleRawView}
            onOpenInstruments={handleOpenInstruments}
            onOpenCandidates={() => dialogs.candidateSignals.open()}
            onOpenHypothesisExplorer={() => dialogs.hypothesisExplorer.open()}
          />
          <CatalogErrorNotice error={catalogError} />
          <OldReadsNotice
            sessionId={sessionId}
            catalogPath={catalogPath}
            profileIds={multiBusProfiles.length > 0 ? multiBusProfiles : sourceProfileId ? [sourceProfileId] : []}
            watchSource={watchSource}
          />
        </>
      }
    >
      {rawViewMode ? (
        <CodeView
          content={rawViewContent}
          onChange={setRawViewContent}
          placeholder={t("import.placeholder")}
        />
      ) : (
        <DashboardGrid
          onOpenPanelConfig={openPanelConfig}
        />
      )}

      <CatalogPickerDialog
        isOpen={dialogs.catalogPicker.isOpen}
        onClose={() => dialogs.catalogPicker.close()}
        selectedPath={catalogPath}
        onSelect={handleCatalogChange}
        title={t("catalogPicker.title")}
      />

      <IoSourcePickerDialog
        {...ioPickerProps}
        isOpen={dialogs.ioSessionPicker.isOpen}
        onClose={() => dialogs.ioSessionPicker.close()}
        ioProfiles={allIOProfiles}
        selectedId={ioProfile}
        defaultId={settings?.default_read_profile}
        onSelect={selectProfile}
        autoImport={autoImportRef.current}
        onAutoImportConsumed={() => { autoImportRef.current = false; }}
        defaultCatalogPath={catalogPath}
        onCatalogSelect={setCatalogPath}
      />

      <SignalPickerDialog
        isOpen={dialogs.signalPicker.isOpen}
        onClose={() => {
          dialogs.signalPicker.close();
          setReplacingSignalIndex(null);
          if (instrumentsMode) {
            setInstrumentsMode(false); // standalone: don't bounce back to panel config
          } else {
            dialogs.panelConfig.open();
          }
        }}
        panelId={configuringPanelId}
        replacingSignalIndex={replacingSignalIndex}
        onReplaceDone={() => setReplacingSignalIndex(null)}
        instrumentsMode={instrumentsMode}
      />

      <PanelConfigDialog
        isOpen={dialogs.panelConfig.isOpen}
        onClose={() => dialogs.panelConfig.close()}
        panelId={configuringPanelId}
        onAddSignals={handleAddSignals}
        onReplaceSignal={handleReplaceSignal}
      />

      <CandidateSignalsDialog
        isOpen={dialogs.candidateSignals.isOpen}
        onClose={() => dialogs.candidateSignals.close()}
      />

      <HypothesisExplorerDialog
        sessionId={sessionId}
        isOpen={dialogs.hypothesisExplorer.isOpen}
        onClose={() => dialogs.hypothesisExplorer.close()}
      />

      <DecoderConflictDialog
        isOpen={dialogs.decoderConflict.isOpen}
        onClose={() => dialogs.decoderConflict.close()}
        options={decoderConflictOptions}
        onSelect={(filename) => {
          const path = buildCatalogPath(filename, decoderDir);
          // The load/attach effect parses + binds once the path is set.
          if (sessionId) useSessionStore.getState().setSessionCatalogPath(sessionId, path);
          else setCatalogPath(path);
        }}
        onSkip={() => {
          // User chose "None" — no decoder for this session
        }}
      />
    </AppLayout>
  );
}

export default withFrameIdFormat(DashboardInner);
