// src/apps/query/Query.tsx
//
// Query app for querying WireTAP backend sources to answer analytical questions
// about CAN bus history. Uses the session system so other apps can share the
// session to visualise discovered timeslices.

import { useCallback, useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { useSettings } from "../../hooks/useSettings";
import { useAllIOProfiles } from "../../hooks/useAllIOProfiles";
import { useIOSessionManager } from "../../hooks/useIOSessionManager";
import { useIOSourcePickerHandlers } from "../../hooks/useIOSourcePickerHandlers";
import { useFrameIdFormat, withFrameIdFormat } from "../../hooks/useFrameIdFormat";
import { useMenuSessionControl } from "../../hooks/useMenuSessionControl";
import { useQueryStore } from "./stores/queryStore";
import { isCaptureSession, useSessionStore } from "../../stores/sessionStore";
import { useSettingsStore } from "../settings/stores/settingsStore";
import { buildCatalogPath } from "../../utils/catalogUtils";
import { getIOKindLabel } from "../../utils/ioKindLabel";
import { getTimeRangeCapableProfiles } from "../../utils/profileTraits";

import { useDialogManager } from "../../hooks/useDialogManager";
import { useQueryQueueSync } from "./hooks/useQueryQueueSync";
import { useQueryHandlers } from "./hooks/useQueryHandlers";
import type { FrameMessage } from "../../types/frame";
import type { PlaybackPosition } from "../../api/io";
import { useCatalogList } from "../../hooks/useCatalogList";
import { useCatalogReload } from "../../hooks/useCatalogReload";

import { addCaptureEvent, type EventDraft } from "../../api/captureEvents";
import { parseCatalogAtPath } from "../../api/catalog";
import type { TimeBounds } from "../../components/TimeBoundsInput";
import AppLayout from "../../components/AppLayout";
import AppTabView, { type TabDefinition, type ProtocolBadge } from "../../components/AppTabView";
import QueryTopBar from "./views/QueryTopBar";
import QueryBuilderPanel from "./views/QueryBuilderPanel";
import QueuePanel from "./views/QueuePanel";
import ResultsPanel from "./views/ResultsPanel";
import StatsPanel from "./views/StatsPanel";
import IoSourcePickerDialog from "../../dialogs/IoSourcePickerDialog";
import ErrorDialog from "../../dialogs/ErrorDialog";
import CatalogErrorNotice from "../../components/CatalogErrorNotice";
import CatalogPickerDialog from "../../dialogs/catalog-picker";
import EventDialog from "../../dialogs/EventDialog";

function QueryInner() {
  const { t } = useTranslation("query");
  const { settings } = useSettings();
  // Saved devices plus any created ad-hoc in the source picker.
  const allIOProfiles = useAllIOProfiles();

  // Tab state
  const [activeTab, setActiveTab] = useState<string>("query");

  // Query store selectors
  const ioProfile = useQueryStore((s) => s.ioProfile);
  const setIoProfile = useQueryStore((s) => s.setIoProfile);
  const captureSourceId = useQueryStore((s) => s.captureSourceId);
  const setCaptureSourceId = useQueryStore((s) => s.setCaptureSourceId);
  const error = useQueryStore((s) => s.error);
  const setError = useQueryStore((s) => s.setError);
  const queue = useQueryStore((s) => s.queue);
  const selectedQueryId = useQueryStore((s) => s.selectedQueryId);
  const catalogPath = useQueryStore((s) => s.catalogPath);
  const setCatalogPath = useQueryStore((s) => s.setCatalogPath);

  const setCatalog = useQueryStore((s) => s.setCatalog);

  // Catalog state — backend-owned list, pushed live.
  const catalogs = useCatalogList();

  // Per-panel frame ID display format (Auto/Hex/Dec toggle in the top bar)
  const { effective: displayIdFormat } = useFrameIdFormat();

  // Time bounds state (for query filtering)
  const [timeBounds, setTimeBounds] = useState<TimeBounds>({
    startTime: "",
    endTime: "",
    maxFrames: undefined,
    timezoneMode: "local",
  });

  // Computed values
  const queueCount = queue.length;
  const pendingCount = queue.filter((q) => q.status === "pending").length;
  const selectedQuery = queue.find((q) => q.id === selectedQueryId) ?? null;
  const selectedOutcome = useQueryStore((s) => (selectedQueryId ? s.outcomes[selectedQueryId] ?? null : null));
  const loadOutcome = useQueryStore((s) => s.loadOutcome);
  const selectedQueryResultCount = selectedQuery?.result_count ?? 0;

  useQueryQueueSync();

  useEffect(() => {
    if (selectedQuery?.status === "completed") loadOutcome(selectedQuery.id);
  }, [selectedQuery?.id, selectedQuery?.status, loadOutcome]);

  // Dialog management
  const dialogs = useDialogManager([
    "ioSessionPicker",
    "error",
    "catalogPicker",
    "addEvent",
  ] as const);


  // Load and parse catalog when path changes
  useEffect(() => {
    if (!catalogPath) {
      setCatalog(null);
      return;
    }

    parseCatalogAtPath(catalogPath)
      .then(setCatalog)
      .catch((e) => {
        console.error("Failed to load catalog:", e);
        setCatalog(null);
      });
  }, [catalogPath, setCatalog]);

  const catalogError = useCatalogReload(catalogPath, async (path) =>
    useQueryStore.getState().reloadCatalog(await parseCatalogAtPath(path)),
  );

  // The Query app works against a database, which means a WireTAP backend.
  const backendProfiles = useMemo(
    () => getTimeRangeCapableProfiles(allIOProfiles),
    [allIOProfiles]
  );

  // Frame callback - frames arrive when user clicks a result row to ingest
  const handleFrames = useCallback((_frames: FrameMessage[]) => {
    // Frames are handled by the session system and shared with other apps
  }, []);

  // Error callback
  const handleError = useCallback(
    (errorMsg: string) => {
      setError(errorMsg);
      dialogs.error.open();
    },
    [setError, dialogs.error]
  );

  // Time update callback
  const handleTimeUpdate = useCallback((_position: PlaybackPosition) => {
    // Time updates are handled by session system
  }, []);

  // Session manager - used when clicking result rows to ingest data
  const manager = useIOSessionManager({
    appName: "query",
    ioProfiles: backendProfiles,
    store: { ioProfile, setIoProfile },
    reopenCaptureId: captureSourceId,
    onFrames: handleFrames,
    onError: handleError,
    onTimeUpdate: handleTimeUpdate,
  });

  // Destructure session state and actions from manager
  const {
    watchSource,
    stopWatch,
    ioProfileName,
    sourceProfileId,
    eventOwner,
    isCaptureMode,
    isStreaming,
    isPaused,
    isStopped,
    joinerCount,
    handleLeave,
    handleDestroy,
    capabilities,
    session,
    watchFrameCount,
    watchUniqueFrameCount,
    selectProfile,
  } = manager;

  // The query source is derived from the session: a capture replay sets
  // sourceProfileId to the capture id (isCaptureMode), otherwise it's a backend
  // profile. Queries target whichever is set — they are mutually exclusive.
  const openedOnCapture = useSessionStore((s) => isCaptureSession(s, session.sessionId));
  const captureId = isCaptureMode && openedOnCapture ? sourceProfileId : null;
  const profileId = captureId ? null : sourceProfileId;

  const sessionKnown = useSessionStore((s) => !!session.sessionId && !!s.sessions[session.sessionId]);
  useEffect(() => {
    if (sessionKnown) setCaptureSourceId(captureId);
  }, [sessionKnown, captureId, setCaptureSourceId]);

  // Subscribe to session's catalogPath. Returns undefined when session doesn't exist
  // in the store yet, null when it exists with no decoder, or a string path.
  const sessionCatalogPath = useSessionStore((s) => {
    const sid = session.sessionId;
    if (!sid) return undefined;
    const sess = s.sessions[sid];
    if (!sess) return undefined;
    return sess.catalogPath;
  });

  // Cross-app decoder sync: when another app (or Session Manager) changes the
  // session's catalogPath to a non-null value, update the local store.
  useEffect(() => {
    if (!sessionCatalogPath || sessionCatalogPath === catalogPath) return;
    setCatalogPath(sessionCatalogPath);
  }, [sessionCatalogPath, catalogPath, setCatalogPath]);

  // Auto-set session decoder from source profile's preferred_catalog when a new session
  // starts. Fires when sessionCatalogPath transitions from undefined to null.
  useEffect(() => {
    if (sessionCatalogPath !== null) return;
    const sid = session.sessionId;
    if (!sid) return;

    if (sourceProfileId) {
      const profiles = useSettingsStore.getState().ioProfiles.profiles;
      const preferred = profiles.find(p => p.id === sourceProfileId)?.preferred_catalog;
      if (preferred) {
        const decoderDir = settings?.decoder_dir;
        // Wait for settings — an empty decoderDir makes buildCatalogPath() emit a bare
        // filename and the attach fails. Re-runs once settings resolve (see deps below).
        if (!decoderDir) return;
        const path = buildCatalogPath(preferred, decoderDir);
        setCatalogPath(path);
        useSessionStore.getState().setSessionCatalogPath(sid, path);
        return;
      }
    }

    // No preferred decoder from profile — carry over any locally loaded decoder
    if (catalogPath) {
      useSessionStore.getState().setSessionCatalogPath(sid, catalogPath);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sessionCatalogPath, session.sessionId, sourceProfileId, settings?.decoder_dir]);

  // Determine active source — a capture replay or a WireTAP backend profile
  const hasSource = !!sourceProfileId;

  // ── Menu session control ──
  useMenuSessionControl({
    panelId: "query",
    sessionState: {
      profileName: ioProfileName ?? null,
      isStreaming,
      isPaused,
      capabilities,
      joinerCount,
    },
    callbacks: {
      onPicker: () => dialogs.ioSessionPicker.open(),
    },
  });

  // Centralised IO picker dialog handlers (connect, skip, etc.)
  const ioPickerProps = useIOSourcePickerHandlers({
    manager,
    closeDialog: () => dialogs.ioSessionPicker.close(),
  });

  // Compose all handlers using the orchestrator hook
  const handlers = useQueryHandlers({
    watchSource,
    stopWatch,
    sourceProfileId,
    openIoSessionPicker: dialogs.ioSessionPicker.open,
    openCatalogPicker: dialogs.catalogPicker.open,
    closeCatalogPicker: dialogs.catalogPicker.close,
    openErrorDialog: dialogs.error.open,
    closeErrorDialog: dialogs.error.close,
    setActiveTab,
  });

  // Get time range from selected query results for an event or an ingest
  const getSelectedQueryTimeRange = useCallback(() => {
    const found = selectedOutcome?.results;
    // Mux statistics results are an object, not a timestamped array
    if (!Array.isArray(found) || found.length === 0) return null;
    // An inventory row spans first→last; everything else is one instant.
    const results = found as ({ timestamp_us: number } | { first_us: number; last_us: number })[];
    const starts = results.map((r) => ("first_us" in r ? r.first_us : r.timestamp_us));
    const ends = results.map((r) => ("last_us" in r ? r.last_us : r.timestamp_us));
    return {
      minTimestampUs: Math.min(...starts),
      maxTimestampUs: Math.max(...ends),
    };
  }, [selectedOutcome]);

  // Handle ingest all results wrapper (gets time range from selected query)
  const handleIngestAllResultsWrapper = useCallback(async () => {
    const timeRange = getSelectedQueryTimeRange();
    if (timeRange) {
      await handlers.handleIngestAllResults(
        timeRange.minTimestampUs,
        timeRange.maxTimestampUs
      );
    }
  }, [handlers, getSelectedQueryTimeRange]);

  // The selected query's results become one event spanning first to last
  const eventDraft = useMemo((): EventDraft | null => {
    const range = getSelectedQueryTimeRange();
    if (!range) return null;
    return { timestampUs: range.minTimestampUs, durationUs: range.maxTimestampUs - range.minTimestampUs, note: "" };
  }, [getSelectedQueryTimeRange]);
  const handleSaveEvent = useCallback(
    async (draft: EventDraft) => {
      if (!eventOwner) return;
      try {
        await addCaptureEvent(eventOwner, draft);
      } catch (e) {
        console.error("Failed to save event:", e);
      }
    },
    [eventOwner]
  );

  // Handle export query wrapper
  const handleExportQueryWrapper = useCallback(() => {
    handlers.handleExportQuery(selectedQuery?.id);
  }, [handlers, selectedQuery]);

  // Handle time bounds change wrapper
  const handleTimeBoundsChangeWrapper = useCallback(
    (bounds: TimeBounds) => {
      handlers.handleTimeBoundsChange(bounds, setTimeBounds);
    },
    [handlers]
  );

  // Tab definitions
  const tabs: TabDefinition[] = useMemo(
    () => [
      { id: "query", label: t("tabs.query") },
      {
        id: "queue",
        label: t("tabs.queue"),
        count: queueCount > 0 ? queueCount : undefined,
        countTone: pendingCount > 0 ? ("warning" as const) : ("success" as const),
      },
      {
        id: "results",
        label: t("tabs.results"),
        count: selectedQueryResultCount > 0 ? selectedQueryResultCount : undefined,
        countTone: "success" as const,
      },
      { id: "stats", label: t("tabs.stats") },
    ],
    [queueCount, pendingCount, selectedQueryResultCount]
  );

  // Protocol badge for data source
  const protocolBadges: ProtocolBadge[] = useMemo(() => {
    if (captureId) return [{ label: t("protocols.capture"), tone: "warning" as const }];
    if (profileId) {
      const profile = allIOProfiles.find((p) => p.id === profileId);
      return [{ label: getIOKindLabel(profile?.kind), tone: "primary" as const }];
    }
    return [];
  }, [captureId, profileId]);

  return (
    <AppLayout
      topBar={
        <>
          <QueryTopBar
            ioProfiles={backendProfiles}
            ioProfile={ioProfile}
            defaultReadProfileId={settings?.default_read_profile}
            catalogs={catalogs}
            catalogPath={catalogPath}
            onOpenCatalogPicker={() => dialogs.catalogPicker.open()}
            onOpenIoSessionPicker={() => dialogs.ioSessionPicker.open()}
            uniqueFrameCount={watchUniqueFrameCount}
            totalFrameCount={watchFrameCount}
            isStreaming={isStreaming || hasSource}
            isPaused={isPaused}
            isStopped={isStopped}
            onPlay={session.start}
            onLeave={handleLeave}
            onStop={isStreaming ? stopWatch : undefined}
            onDestroy={handleDestroy}
          />
          <CatalogErrorNotice error={catalogError} />
        </>
      }
    >
      {/* Tab view: Query Builder / Queue / Results */}
      <AppTabView
        tabs={tabs}
        activeTab={activeTab}
        onTabChange={setActiveTab}
        protocolLabel="DB"
        protocolBadges={protocolBadges}
        isStreaming={isStreaming || hasSource}
        contentArea={{ className: "p-0" }}
      >
        {activeTab === "query" && (
          <QueryBuilderPanel
            profileId={profileId}
            captureId={captureId}
            disabled={!hasSource}
            timeBounds={timeBounds}
            onTimeBoundsChange={handleTimeBoundsChangeWrapper}
            displayIdFormat={displayIdFormat}
          />
        )}
        {activeTab === "queue" && (
          <QueuePanel
            onSelectQuery={handlers.handleSelectQuery}
            onRemoveQuery={handlers.handleRemoveQuery}
          />
        )}
        {activeTab === "results" && (
          <ResultsPanel
            selectedQuery={selectedQuery}
            outcome={selectedOutcome}
            onIngestEvent={handlers.handleIngestAroundEvent}
            onIngestAll={handleIngestAllResultsWrapper}
            onExport={handleExportQueryWrapper}
            onAddEvent={eventOwner && eventDraft ? () => dialogs.addEvent.open() : undefined}
          />
        )}
        {activeTab === "stats" && (
          captureId
            ? <div className="flex flex-col items-center justify-center h-full p-8 text-center">
                <p className="text-xs text-muted">
                  {t("stats.backendOnly")}
                </p>
              </div>
            : <StatsPanel profileId={profileId} />
        )}
      </AppTabView>

      {/* Data Source picker — captures (replay) and WireTAP backend profiles only */}
      <IoSourcePickerDialog
        mode="connect"
        hideSessions
        {...ioPickerProps}
        isOpen={dialogs.ioSessionPicker.isOpen}
        onClose={() => dialogs.ioSessionPicker.close()}
        ioProfiles={backendProfiles}
        selectedId={sourceProfileId}
        defaultId={settings?.default_read_profile}
        onSelect={selectProfile}
      />

      {/* Error Dialog */}
      <ErrorDialog
        isOpen={dialogs.error.isOpen || error !== null}
        title={t("errors.queryTitle")}
        message={error || t("errors.generic")}
        onClose={handlers.handleCloseError}
      />

      {/* Catalog Picker Dialog */}
      <CatalogPickerDialog
        isOpen={dialogs.catalogPicker.isOpen}
        onClose={() => dialogs.catalogPicker.close()}
        selectedPath={catalogPath}
        onSelect={(path: string) => {
          handlers.handleCatalogChange(path);
          const sid = session.sessionId;
          if (sid) useSessionStore.getState().setSessionCatalogPath(sid, path);
        }}
      />

      <EventDialog
        isOpen={dialogs.addEvent.isOpen}
        initial={eventDraft}
        onClose={() => dialogs.addEvent.close()}
        onSave={handleSaveEvent}
      />
    </AppLayout>
  );
}

export default withFrameIdFormat(QueryInner);
