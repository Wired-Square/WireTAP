// src/apps/session-manager/views/SessionDetailPanel.tsx

import { useState, useEffect, useCallback, useRef } from "react";
import { useTranslation } from "react-i18next";
import { Play, Pause, Square, Trash2, UserMinus, Plus, X, Save, Unplug, Plug } from "../../../components/icons";
import { useSessionManagerStore } from "../stores/sessionManagerStore";
import { useSettingsStore } from "../../settings/stores/settingsStore";
import { useSessionStore } from "../../../stores/sessionStore";
import { getStateType, getVirtualBusStates, setVirtualBusTrafficEnabled, setVirtualBusCadence, addVirtualBus, removeVirtualBus, type ActiveSessionInfo, type AppInstanceInfo, type VirtualBusState, type IOStateType } from "../../../api/io";
import type { IOProfile } from "../../../hooks/useSettings";
import { formatWindowName } from "../../../utils/windowName";
import { iconSm } from "../../../styles/spacing";
import { emptyStateText } from "../../../styles/typography";
import { tlog } from "../../../api/settings";
import { useCatalogList } from "../../../hooks/useCatalogList";
import { Button, IconButton } from "../../../components/Button";
import { Badge } from "../../../components/Badge";
import { protocolLabel, protocolTone } from "../../../utils/profileTraits";
import { appTitle } from "../../registry";
import { ioStateLabel } from "../stores/sessionLogStore";
import { appNodeLabel } from "../utils/appNodeLabel";
import { Checkbox, Input, Select } from "../../../components/forms";

interface SessionDetailPanelProps {
  sessions: ActiveSessionInfo[];
  profiles: IOProfile[];
  openApps?: AppInstanceInfo[];
  onStartSession: (sessionId: string) => void;
  onStopSession: (sessionId: string) => void;
  onPauseSession: (sessionId: string) => void;
  onResumeSession: (sessionId: string) => void;
  onDestroySession: (sessionId: string) => void;
  onEvictSubscriber: (sessionId: string, subscriberId: string) => void;
  onAddSource: (sessionId: string) => void;
  onRemoveSource: (sessionId: string, profileId: string) => void;
  onDisableBusMapping: (sessionId: string, profileId: string, deviceBus: number) => void;
  onConnectAppToSession?: (sessionId: string, appName: string) => void;
}

export default function SessionDetailPanel({
  sessions,
  profiles,
  openApps,
  onStartSession,
  onStopSession,
  onPauseSession,
  onResumeSession,
  onDestroySession,
  onEvictSubscriber,
  onAddSource,
  onRemoveSource,
  onDisableBusMapping,
  onConnectAppToSession,
}: SessionDetailPanelProps) {
  const { t } = useTranslation("sessionManager");
  const selectedNode = useSessionManagerStore((s) => s.selectedNode);
  const setSelectedNode = useSessionManagerStore((s) => s.setSelectedNode);

  if (!selectedNode) {
    return (
      <div className="w-64 border-l border-default bg-surface p-4">
        <p className={emptyStateText}>
          {t("detail.emptyPrompt")}
        </p>
      </div>
    );
  }

  // Find the relevant data based on node type
  const renderContent = () => {
    if (selectedNode.type === "session") {
      const sessionId = selectedNode.id.replace("session-", "");
      const session = sessions.find((s) => s.session_id === sessionId);
      if (!session) return <p className="text-sm text-muted">{t("detail.sessionNotFound")}</p>;

      return <SessionDetails session={session} profiles={profiles} openApps={openApps} onStart={onStartSession} onStop={onStopSession} onPause={onPauseSession} onResume={onResumeSession} onDestroy={onDestroySession} onAddSource={onAddSource} onDisableBusMapping={onDisableBusMapping} onConnectApp={onConnectAppToSession} />;
    }

    if (selectedNode.type === "source") {
      const profileId = selectedNode.id.replace("source-", "");
      const profile = profiles.find((p) => p.id === profileId);
      if (!profile) return <p className="text-sm text-muted">{t("detail.profileNotFound")}</p>;

      return <SourceDetails profile={profile} sessions={sessions} onRemoveSource={onRemoveSource} onDisableBusMapping={onDisableBusMapping} />;
    }

    if (selectedNode.type === "app") {
      // Unconnected app node is `app::${instanceId}` (no session id in the middle).
      const parts = selectedNode.id.split("::");
      if (parts.length === 2) {
        const instance = openApps?.find((a) => a.instance_id === parts[1]);
        return <UnconnectedAppDetails instance={instance} fallbackId={parts[1]} sessions={sessions} onConnectApp={onConnectAppToSession} />;
      }
      return <AppDetails nodeId={selectedNode.id} sessions={sessions} openApps={openApps} onEvict={onEvictSubscriber} />;
    }

    if (selectedNode.type === "edge") {
      return <EdgeDetails edgeId={selectedNode.id} sessions={sessions} profiles={profiles} openApps={openApps} onDisableBusMapping={onDisableBusMapping} onEvictSubscriber={onEvictSubscriber} />;
    }

    return null;
  };

  return (
    <div className="w-64 h-full min-h-0 border-l border-default bg-surface flex flex-col">
      {/* Header */}
      <div className="flex items-center justify-between px-3 py-2 border-b border-default">
        <span className="text-sm font-medium text-primary">{t(`detail.headers.${selectedNode.type}`)}</span>
        <IconButton
          onClick={() => setSelectedNode(null)}
          size="sm"
        >
          <X className={iconSm} />
        </IconButton>
      </div>

      {/* Content */}
      <div className="flex-1 overflow-y-auto p-3">
        {renderContent()}
      </div>
    </div>
  );
}

// Session details sub-component
function SessionDetails({
  session,
  profiles,
  openApps,
  onStart,
  onStop,
  onPause,
  onResume,
  onDestroy,
  onAddSource,
  onDisableBusMapping,
  onConnectApp,
}: {
  session: ActiveSessionInfo;
  profiles: IOProfile[];
  openApps?: AppInstanceInfo[];
  onStart: (id: string) => void;
  onStop: (id: string) => void;
  onPause: (id: string) => void;
  onResume: (id: string) => void;
  onDestroy: (id: string) => void;
  onAddSource: (id: string) => void;
  onDisableBusMapping: (sessionId: string, profileId: string, deviceBus: number) => void;
  onConnectApp?: (sessionId: string, appName: string) => void;
}) {
  const { t } = useTranslation("sessionManager");
  const isRunning = session.state.type === "Running";
  const isStopped = session.state.type === "Stopped";
  const isPaused = session.state.type === "Paused";
  const canPause = session.capabilities.can_pause;

  return (
    <div className="space-y-4">
      {/* Session ID */}
      <div>
        <label className="text-xs text-muted uppercase tracking-wide">
          {t("detail.labels.sessionId")}
        </label>
        <p className="text-sm text-primary font-mono break-all">
          {session.session_id}
        </p>
      </div>

      {/* State */}
      <div>
        <label className="text-xs text-muted uppercase tracking-wide">
          {t("detail.labels.state")}
        </label>
        <p className={`text-sm font-medium ${
          isRunning ? "text-success" :
          isStopped ? "text-warning" :
          isPaused ? "text-info" :
          "text-danger"
        }`}>
          {ioStateLabel(session.state)}
        </p>
      </div>

      {/* Device Type */}
      <div>
        <label className="text-xs text-muted uppercase tracking-wide">
          {t("detail.labels.deviceType")}
        </label>
        <p className="text-sm text-primary">
          {session.source_type}
        </p>
      </div>

      {/* Sources */}
      {session.source_profile_ids.length > 0 && (
        <div>
          <label className="text-xs text-muted uppercase tracking-wide">
            {t("detail.labels.sources")}
          </label>
          <div className="mt-1 space-y-1.5">
            {session.source_profile_ids.map((id) => {
              const profile = profiles.find((p) => p.id === id);
              const config = session.broker_configs?.find((c) => c.profile_id === id);
              const enabledMappings = config?.bus_mappings.filter((m) => m.enabled) ?? [];
              return (
                <div key={id}>
                  <p className="text-sm text-primary">
                    {profile?.name ?? id}
                    {profile && <span className="text-muted ml-1">({profile.kind})</span>}
                  </p>
                  {enabledMappings.length > 0 && (
                    <div className="ml-2 mt-0.5 space-y-0.5">
                      {enabledMappings.map((m) => {
                        // Don't show trash if this is the last enabled mapping on the last source
                        const totalEnabledAcrossSources = session.broker_configs?.reduce(
                          (sum, c) => sum + (c.bus_mappings.filter((b) => b.enabled).length), 0
                        ) ?? 0;
                        const canDisable = totalEnabledAcrossSources > 1;
                        return (
                          <div key={`${m.device_bus}-${m.output_bus}`} className="flex items-center gap-1 text-xs text-muted font-mono">
                            <span>bus{m.device_bus} → bus{m.output_bus}</span>
                            {canDisable && (
                              <IconButton
                                onClick={() => onDisableBusMapping(session.session_id, id, m.device_bus)}
                                tone="danger"
                                size="xs"
                                title={t("detail.signalGen.removeMapping", { bus: m.device_bus })}
                              >
                                <Trash2 size={10} />
                              </IconButton>
                            )}
                          </div>
                        );
                      })}
                    </div>
                  )}
                </div>
              );
            })}
          </div>
        </div>
      )}

      {/* Apps */}
      <div>
        <label className="text-xs text-muted uppercase tracking-wide">
          {t("detail.labels.apps")}
        </label>
        <p className="text-sm text-primary">
          {session.subscriber_count}
        </p>
      </div>

      {/* Decoder — editable dropdown, syncs to all apps sharing the session */}
      <SessionDecoderPicker session={session} />

      {/* Buffer Info */}
      {session.capture_id && (
        <div>
          <label className="text-xs text-muted uppercase tracking-wide">
            {t("detail.labels.buffer")}
          </label>
          <p className="text-sm text-primary">
            {t("detail.values.framesCount", { count: session.capture_frame_count ?? 0 })}
          </p>
        </div>
      )}

      {/* Streaming */}
      <div>
        <label className="text-xs text-muted uppercase tracking-wide">
          {t("detail.labels.streaming")}
        </label>
        <p className={`text-sm ${session.is_streaming ? "text-success" : "text-muted"}`}>
          {session.is_streaming ? t("detail.values.yes") : t("detail.values.no")}
        </p>
      </div>

      {/* Capabilities */}
      <div>
        <label className="text-xs text-muted uppercase tracking-wide">
          {t("detail.labels.capabilities")}
        </label>
        <div className="flex flex-wrap gap-1 mt-1">
          {session.capabilities.traits.protocols.map((protocol) => (
            <Badge key={protocol} tone={protocolTone(protocol)}>
              {protocolLabel(protocol)}
            </Badge>
          ))}
          {session.capabilities.traits.temporal_mode === "realtime" && (
            <Badge tone="warning">{t("detail.values.realtime")}</Badge>
          )}
          {session.capabilities.traits.tx_frames && (
            <Badge tone="primary">{t("detail.values.transmit")}</Badge>
          )}
          {session.capabilities.can_pause && (
            <Badge tone="purple">{t("detail.values.pause")}</Badge>
          )}
          {session.capabilities.supports_time_range && (
            <Badge tone="success">{t("detail.values.timeRange")}</Badge>
          )}
        </div>
      </div>

      {/* Actions */}
      <div className="pt-2 border-t border-default">
        <label className="text-xs text-muted uppercase tracking-wide mb-2 block">
          {t("detail.labels.actions")}
        </label>
        <div className="flex flex-wrap gap-2">
          {isStopped && (
            <Button
              onClick={() => onStart(session.session_id)}
              variant="tonal"
              tone="success"
              size="sm"
            >
              <Play className={iconSm} />
              {t("detail.actions.start")}
            </Button>
          )}
          {isRunning && (
            <Button
              onClick={() => onStop(session.session_id)}
              variant="tonal"
              tone="warning"
              size="sm"
            >
              <Square className={iconSm} />
              {t("detail.actions.stop")}
            </Button>
          )}
          {isRunning && canPause && (
            <Button
              onClick={() => onPause(session.session_id)}
              variant="tonal"
              tone="primary"
              size="sm"
            >
              <Pause className={iconSm} />
              {t("detail.actions.pause")}
            </Button>
          )}
          {isPaused && (
            <Button
              onClick={() => onResume(session.session_id)}
              variant="tonal"
              tone="success"
              size="sm"
            >
              <Play className={iconSm} />
              {t("detail.actions.resume")}
            </Button>
          )}
          {session.source_type === "realtime" && (
            <Button
              onClick={() => onAddSource(session.session_id)}
              variant="tonal"
              tone="purple"
              size="sm"
            >
              <Plus className={iconSm} />
              {t("detail.actions.addSource")}
            </Button>
          )}
          <Button
            onClick={() => onDestroy(session.session_id)}
            variant="tonal"
            tone="danger"
            size="sm"
          >
            <Trash2 className={iconSm} />
            {t("detail.actions.destroy")}
          </Button>
        </div>
      </div>

      {/* Connect unconnected apps — open app instances (any window) not on a session.
          Dedup by app type so we offer each app once, even with multiple windows. */}
      {onConnectApp && openApps && (() => {
        const connectedApps = new Set(session.subscribers.map((l) => (l.app_name || l.subscriber_id).toLowerCase()));
        const unconnected = [
          ...new Set(
            openApps
              .filter((a) => a.session_id == null && !connectedApps.has(a.app_name.toLowerCase()))
              .map((a) => a.app_name)
          ),
        ];
        if (unconnected.length === 0) return null;
        return (
          <div className="pt-2 border-t border-default">
            <label className="text-xs text-muted uppercase tracking-wide mb-2 block">
              {t("detail.labels.connectApp")}
            </label>
            <div className="space-y-1">
              {unconnected.map((appName) => (
                <Button
                  key={appName}
                  onClick={() => onConnectApp(session.session_id, appName)}
                  variant="tonal"
                  tone="cyan"
                  size="sm"
                >
                  <Plug className={iconSm} />
                  {appTitle(t, appName)}
                </Button>
              ))}
            </div>
          </div>
        );
      })()}
    </div>
  );
}

// Source (profile) details sub-component
function SourceDetails({ profile, sessions, onRemoveSource, onDisableBusMapping }: {
  profile: IOProfile;
  sessions: ActiveSessionInfo[];
  onRemoveSource: (sessionId: string, profileId: string) => void;
  onDisableBusMapping: (sessionId: string, profileId: string, deviceBus: number) => void;
}) {
  const { t } = useTranslation("sessionManager");
  // Find sessions that use this profile as a source
  const usingSessions = sessions.filter((s) => s.source_profile_ids.includes(profile.id));

  return (
    <div className="space-y-4">
      <div>
        <label className="text-xs text-muted uppercase tracking-wide">
          {t("detail.labels.profileName")}
        </label>
        <p className="text-sm text-primary">
          {profile.name}
        </p>
      </div>

      <div>
        <label className="text-xs text-muted uppercase tracking-wide">
          {t("detail.labels.profileId")}
        </label>
        <p className="text-sm text-primary font-mono break-all">
          {profile.id}
        </p>
      </div>

      <div>
        <label className="text-xs text-muted uppercase tracking-wide">
          {t("detail.labels.deviceType")}
        </label>
        <p className="text-sm text-primary">
          {profile.kind}
        </p>
      </div>

      {/* Preferred Decoder */}
      <div>
        <label className="text-xs text-muted uppercase tracking-wide">
          {t("detail.labels.preferredDecoder")}
        </label>
        <p className={`text-sm ${profile.preferred_catalog ? "text-primary" : "text-muted"}`}>
          {profile.preferred_catalog ?? t("detail.values.none")}
        </p>
      </div>

      {/* Bus Mappings */}
      {usingSessions.length > 0 && usingSessions.some((s) => {
        const config = s.broker_configs?.find((c) => c.profile_id === profile.id);
        return config?.bus_mappings.some((m) => m.enabled);
      }) && (
        <div>
          <label className="text-xs text-muted uppercase tracking-wide">
            {t("detail.labels.busMappings")}
          </label>
          {usingSessions.map((s) => {
            const config = s.broker_configs?.find((c) => c.profile_id === profile.id);
            const enabledMappings = config?.bus_mappings.filter((m) => m.enabled) ?? [];
            if (enabledMappings.length === 0) return null;
            return (
              <div key={s.session_id} className="mt-1">
                {usingSessions.length > 1 && (
                  <p className="text-xs text-muted font-mono">{s.session_id}</p>
                )}
                <div className="ml-2 space-y-0.5">
                  {enabledMappings.map((m) => {
                    const totalEnabled = s.broker_configs?.reduce(
                      (sum, c) => sum + (c.bus_mappings.filter((b) => b.enabled).length), 0
                    ) ?? 0;
                    const canDisable = totalEnabled > 1;
                    return (
                      <div key={`${m.device_bus}-${m.output_bus}`} className="flex items-center gap-1 text-xs text-primary font-mono">
                        <span>bus{m.device_bus} → bus{m.output_bus}</span>
                        {canDisable && (
                          <IconButton
                            onClick={() => onDisableBusMapping(s.session_id, profile.id, m.device_bus)}
                            tone="danger"
                            size="xs"
                            title={t("detail.signalGen.removeMapping", { bus: m.device_bus })}
                          >
                            <Trash2 size={10} />
                          </IconButton>
                        )}
                      </div>
                    );
                  })}
                </div>
              </div>
            );
          })}
        </div>
      )}

      {/* Signal Generator controls (virtual devices only) */}
      {profile.kind === "virtual" && usingSessions.length > 0 && (
        <VirtualSignalGenControls
          profile={profile}
          sessionId={usingSessions[0].session_id}
          sessionState={getStateType(usingSessions[0].state)}
        />
      )}

      {/* Actions — remove from session (only if session has more than 1 source) */}
      {usingSessions.some((s) => s.source_profile_ids.length > 1) && (
        <div className="pt-2 border-t border-default">
          <label className="text-xs text-muted uppercase tracking-wide mb-2 block">
            {t("detail.labels.actions")}
          </label>
          {usingSessions.map((s) =>
            s.source_profile_ids.length > 1 ? (
              <Button
                key={s.session_id}
                onClick={() => onRemoveSource(s.session_id, profile.id)}
                variant="tonal"
                tone="danger"
                size="sm"
              >
                <Trash2 className={iconSm} />
                {t("detail.actions.removeFrom", { sessionId: s.session_id })}
              </Button>
            ) : null
          )}
        </div>
      )}
    </div>
  );
}

// Signal generator runtime controls for virtual device sources
function VirtualSignalGenControls({ profile, sessionId, sessionState }: { profile: IOProfile; sessionId: string; sessionState: IOStateType }) {
  const { t } = useTranslation("sessionManager");
  const [busStates, setBusStates] = useState<VirtualBusState[]>([]);
  const [loading, setLoading] = useState(true);
  const [dirty, setDirty] = useState(false);
  // Track which buses exist in the running backend (for live toggle/cadence)
  const runtimeBuses = useRef<Set<number>>(new Set());
  const cadenceTimers = useRef<Record<number, ReturnType<typeof setTimeout>>>({});
  const updateProfile = useSettingsStore((s) => s.updateProfile);

  // Load bus states when session is running
  useEffect(() => {
    if (sessionState !== "running") {
      setBusStates([]);
      setLoading(false);
      setDirty(false);
      runtimeBuses.current.clear();
      return;
    }
    setLoading(true);
    getVirtualBusStates(sessionId)
      .then((states) => {
        setBusStates(states);
        runtimeBuses.current = new Set(states.map((s) => s.bus));
        setDirty(false);
      })
      .catch(() => setBusStates([]))
      .finally(() => setLoading(false));
  }, [sessionId, sessionState]);

  const handleToggle = useCallback(async (bus: number, enabled: boolean) => {
    setBusStates((prev) => prev.map((s) => s.bus === bus ? { ...s, enabled } : s));
    setDirty(true);
    // Only send to backend if bus exists at runtime
    if (!runtimeBuses.current.has(bus)) return;
    try {
      await setVirtualBusTrafficEnabled(sessionId, bus, enabled);
    } catch (e) {
      tlog.debug(`[session-manager] Failed to toggle bus ${bus}: ${e}`);
      setBusStates((prev) => prev.map((s) => s.bus === bus ? { ...s, enabled: !enabled } : s));
    }
  }, [sessionId]);

  const handleCadenceChange = useCallback((bus: number, value: string) => {
    const hz = parseFloat(value);
    if (isNaN(hz)) return;
    setBusStates((prev) => prev.map((s) => s.bus === bus ? { ...s, frame_rate_hz: hz } : s));
    setDirty(true);
    // Only send to backend if bus exists at runtime
    if (!runtimeBuses.current.has(bus)) return;
    if (cadenceTimers.current[bus]) clearTimeout(cadenceTimers.current[bus]);
    cadenceTimers.current[bus] = setTimeout(async () => {
      try {
        await setVirtualBusCadence(sessionId, bus, hz);
      } catch (e) {
        tlog.debug(`[session-manager] Failed to set cadence for bus ${bus}: ${e}`);
      }
    }, 300);
  }, [sessionId]);

  const handleAddBus = useCallback(async () => {
    const usedBuses = new Set(busStates.map((s) => s.bus));
    let nextBus = 0;
    while (usedBuses.has(nextBus) && nextBus < 8) nextBus++;
    if (nextBus >= 8) return;
    const newBus: VirtualBusState = { bus: nextBus, enabled: true, frame_rate_hz: 10 };
    setBusStates((prev) => [...prev, newBus]);
    setDirty(true);
    // Hot-add to running session
    if (runtimeBuses.current.size > 0) {
      try {
        const trafficType = (profile.connection as Record<string, unknown>)?.traffic_type as string || "can";
        await addVirtualBus(sessionId, nextBus, trafficType, 10);
        runtimeBuses.current.add(nextBus);
      } catch (e) {
        tlog.debug(`[session-manager] Failed to hot-add bus ${nextBus}: ${e}`);
      }
    }
  }, [busStates, sessionId, profile]);

  const handleRemoveBus = useCallback(async (bus: number) => {
    setBusStates((prev) => prev.filter((s) => s.bus !== bus));
    setDirty(true);
    // Hot-remove from running session
    if (runtimeBuses.current.has(bus)) {
      try {
        await removeVirtualBus(sessionId, bus);
        runtimeBuses.current.delete(bus);
      } catch (e) {
        tlog.debug(`[session-manager] Failed to hot-remove bus ${bus}: ${e}`);
      }
    }
  }, [sessionId]);

  const handleSaveToProfile = useCallback(() => {
    const interfaces = busStates.map((bs) => ({
      bus: bs.bus,
      signal_generator: bs.enabled,
      frame_rate_hz: bs.frame_rate_hz,
    }));
    const updated = {
      ...profile,
      connection: { ...profile.connection, interfaces },
    } as IOProfile;
    updateProfile(profile.id, updated);
    setDirty(false);
    tlog.debug(`[session-manager] Saved signal generator settings to profile ${profile.id}`);
  }, [busStates, profile, updateProfile]);

  if (sessionState !== "running") return null;
  if (loading) return null;
  if (busStates.length === 0) return null;

  return (
    <div className="pt-2 border-t border-default">
      <div className="flex items-center justify-between mb-2">
        <label className="text-xs text-muted uppercase tracking-wide">
          {t("detail.labels.signalGenerator")}
        </label>
        {busStates.length < 8 && (
          <IconButton
            onClick={handleAddBus}
            size="xs"
            title={t("detail.signalGen.addBus")}
          >
            <Plus className={iconSm} />
          </IconButton>
        )}
      </div>
      <div className="space-y-2">
        {busStates.map((bs) => (
          <div key={bs.bus} className="flex items-center gap-2">
            <label className="flex items-center gap-1.5 shrink-0">
              <Checkbox
                checked={bs.enabled}
                onChange={(e) => handleToggle(bs.bus, e.target.checked)}
                size="sm"
              />
              <span className="text-xs text-primary w-10">{t("common:busNumber", { bus: bs.bus })}</span>
            </label>
            <Input
              type="number"
              min="1"
              max="1000"
              step="1"
              value={bs.frame_rate_hz}
              onChange={(e) => handleCadenceChange(bs.bus, e.target.value)}
              disabled={!bs.enabled}
              size="xs"
              className="w-16"
            />
            <span className="text-xs text-muted">{t("detail.signalGen.hz")}</span>
            {busStates.length > 1 && (
              <IconButton
                onClick={() => handleRemoveBus(bs.bus)}
                tone="danger"
                size="xs"
                title={t("detail.signalGen.removeBus", { bus: bs.bus })}
              >
                <Trash2 size={12} />
              </IconButton>
            )}
          </div>
        ))}
      </div>
      {dirty && (
        <Button
          onClick={handleSaveToProfile}
          variant="solid"
          tone="primary"
          size="sm"
          className="mt-2"
        >
          <Save className={iconSm} />
          {t("detail.actions.saveToProfile")}
        </Button>
      )}
    </div>
  );
}

// Decoder picker for a session — reads/writes the session-level catalogPath from sessionStore.
// Apps sharing the session will see the change via their cross-app sync effects.
function SessionDecoderPicker({ session }: { session: ActiveSessionInfo }) {
  const { t } = useTranslation("sessionManager");
  const catalogs = useCatalogList();
  const sessionCatalogPath = useSessionStore(
    (s) => s.sessions[session.session_id]?.catalogPath ?? null
  );

  // Convert full path to filename for dropdown value
  const currentFilename = sessionCatalogPath
    ? catalogs.find((c) => c.path === sessionCatalogPath)?.filename
      ?? sessionCatalogPath.split("/").pop()
      ?? ""
    : "";

  const handleChange = (filename: string) => {
    if (!filename) {
      tlog.debug(`[session-manager] Clearing session decoder for ${session.session_id}`);
      useSessionStore.getState().setSessionCatalogPath(session.session_id, null);
      return;
    }
    const catalog = catalogs.find((c) => c.filename === filename);
    const path = catalog?.path ?? filename;
    tlog.debug(`[session-manager] Setting session decoder → ${path}`);
    useSessionStore.getState().setSessionCatalogPath(session.session_id, path);
  };

  return (
    <div>
      <label className="text-xs text-muted uppercase tracking-wide">
        {t("detail.labels.decoder")}
      </label>
      <Select
        className="mt-1"
        value={currentFilename}
        onChange={(e) => handleChange(e.target.value)}
      >
        <option value="">{t("detail.values.none")}</option>
        {catalogs.map((c) => (
          <option key={c.filename} value={c.filename}>
            {c.name}
          </option>
        ))}
      </Select>
    </div>
  );
}

// Shared "Window" detail row (renders nothing when the window is unknown).
function WindowField({ windowLabel }: { windowLabel?: string }) {
  const { t } = useTranslation("sessionManager");
  if (!windowLabel) return null;
  return (
    <div>
      <label className="text-xs text-muted uppercase tracking-wide">
        {t("detail.labels.window")}
      </label>
      <p className="text-sm text-primary">
        {formatWindowName(windowLabel)}
      </p>
    </div>
  );
}

// Unconnected app details sub-component
function UnconnectedAppDetails({
  instance,
  fallbackId,
  sessions,
  onConnectApp,
}: {
  instance?: AppInstanceInfo;
  fallbackId: string;
  sessions: ActiveSessionInfo[];
  onConnectApp?: (sessionId: string, appName: string) => void;
}) {
  const { t } = useTranslation("sessionManager");
  const displayId = instance?.display_id ?? fallbackId;
  const appType = instance?.app_name ?? fallbackId;
  return (
    <div className="space-y-4">
      <div>
        <label className="text-xs text-muted uppercase tracking-wide">
          {t("detail.labels.app")}
        </label>
        <p className="text-sm text-primary font-mono">
          {displayId}
        </p>
      </div>

      <WindowField windowLabel={instance?.window_label} />

      <div>
        <label className="text-xs text-muted uppercase tracking-wide">
          {t("detail.labels.status")}
        </label>
        <p className="text-sm text-muted">
          {t("detail.values.notConnected")}
        </p>
      </div>

      {/* Connect to session */}
      {onConnectApp && sessions.length > 0 && (
        <div className="pt-2 border-t border-default">
          <label className="text-xs text-muted uppercase tracking-wide mb-2 block">
            {t("detail.labels.connectToSession")}
          </label>
          <div className="space-y-1">
            {sessions.map((s) => (
              <Button
                key={s.session_id}
                onClick={() => onConnectApp(s.session_id, appType)}
                variant="tonal"
                tone="cyan"
                size="sm"
              >
                <Plug className={iconSm} />
                <span className="font-mono truncate">{s.session_id}</span>
              </Button>
            ))}
          </div>
        </div>
      )}
    </div>
  );
}

// Edge (connection) details sub-component
function EdgeDetails({
  edgeId,
  sessions,
  profiles,
  openApps,
  onDisableBusMapping,
  onEvictSubscriber,
}: {
  edgeId: string;
  sessions: ActiveSessionInfo[];
  profiles: IOProfile[];
  openApps?: AppInstanceInfo[];
  onDisableBusMapping: (sessionId: string, profileId: string, deviceBus: number) => void;
  onEvictSubscriber: (sessionId: string, subscriberId: string) => void;
}) {
  const { t } = useTranslation("sessionManager");
  // Parse edge ID to determine type
  // Source→Session: "edge-{profileId}-{sessionId}-b{deviceBus}-b{outputBus}"
  // Session→Listener: "edge-{sessionId}::{subscriberId}"

  if (edgeId.includes("::")) {
    // Session → Listener edge
    const match = edgeId.match(/^edge-(.+?)::(.+)$/);
    if (!match) return <p className="text-sm text-muted">{t("detail.edgeNotFound")}</p>;
    const [, sessionId, subscriberId] = match;
    const session = sessions.find((s) => s.session_id === sessionId);
    const listener = session?.subscribers.find((l) => l.subscriber_id === subscriberId);
    const displayId = openApps?.find((a) => a.instance_id === subscriberId)?.display_id ?? subscriberId;
    const label = appNodeLabel(t, listener?.app_name ?? "", displayId);

    return (
      <div className="space-y-4">
        <div>
          <label className="text-xs text-muted uppercase tracking-wide">
            {t("detail.labels.type")}
          </label>
          <p className="text-sm text-primary">
            {t("detail.values.sessionToApp")}
          </p>
        </div>

        <div>
          <label className="text-xs text-muted uppercase tracking-wide">
            {t("detail.labels.session")}
          </label>
          <p className="text-sm text-primary font-mono break-all">
            {sessionId}
          </p>
        </div>

        <div>
          <label className="text-xs text-muted uppercase tracking-wide">
            {t("detail.labels.app")}
          </label>
          <p className="text-sm text-primary font-mono">
            {label}
          </p>
          {listener && label === displayId && (
            <p className="text-xs text-muted">
              {appTitle(t, listener.app_name || subscriberId)}
            </p>
          )}
        </div>

        <div className="pt-2 border-t border-default">
          <Button
            onClick={() => onEvictSubscriber(sessionId, subscriberId)}
            variant="tonal"
            tone="danger"
            size="sm"
          >
            <Unplug className={iconSm} />
            {t("detail.actions.disconnect")}
          </Button>
        </div>
      </div>
    );
  }

  // Source → Session edge: "edge-{profileId}-{sessionId}-b{deviceBus}-b{outputBus}"
  // Both profileId and sessionId may contain hyphens, so parse from the suffix.
  const busSuffix = edgeId.match(/-b(\d+)-b(\d+)$/);
  if (!busSuffix) {
    return (
      <div className="space-y-4">
        <div>
          <label className="text-xs text-muted uppercase tracking-wide">
            {t("detail.labels.type")}
          </label>
          <p className="text-sm text-primary">
            {t("detail.values.deviceToSession")}
          </p>
        </div>
      </div>
    );
  }

  const deviceBusStr = busSuffix[1];
  const outputBusStr = busSuffix[2];
  // Strip "edge-" prefix and "-bN-bN" suffix to get "{profileId}-{sessionId}"
  const middle = edgeId.slice(5, edgeId.length - busSuffix[0].length);
  // Find matching profile+session by trying known session IDs
  let profileId = "";
  let sessionId = "";
  for (const s of sessions) {
    if (middle.endsWith(`-${s.session_id}`)) {
      sessionId = s.session_id;
      profileId = middle.slice(0, middle.length - s.session_id.length - 1);
      break;
    }
  }
  const deviceBus = parseInt(deviceBusStr, 10);
  const outputBus = parseInt(outputBusStr, 10);
  const profile = profiles.find((p) => p.id === profileId);
  const session = sessions.find((s) => s.session_id === sessionId);

  // Can we disable this mapping? Only if it's not the last enabled mapping
  const totalEnabled = session?.broker_configs?.reduce(
    (sum, c) => sum + (c.bus_mappings.filter((b) => b.enabled).length), 0
  ) ?? 0;
  const canDisable = totalEnabled > 1;

  return (
    <div className="space-y-4">
      <div>
        <label className="text-xs text-muted uppercase tracking-wide">
          {t("detail.labels.type")}
        </label>
        <p className="text-sm text-primary">
          {t("detail.values.deviceToSession")}
        </p>
      </div>

      <div>
        <label className="text-xs text-muted uppercase tracking-wide">
          {t("detail.labels.device")}
        </label>
        <p className="text-sm text-primary">
          {profile?.name ?? profileId}
        </p>
      </div>

      <div>
        <label className="text-xs text-muted uppercase tracking-wide">
          {t("detail.labels.busMapping")}
        </label>
        <p className="text-sm text-primary font-mono">
          bus{deviceBus} → bus{outputBus}
        </p>
      </div>

      <div>
        <label className="text-xs text-muted uppercase tracking-wide">
          {t("detail.labels.session")}
        </label>
        <p className="text-sm text-primary font-mono break-all">
          {sessionId}
        </p>
      </div>

      {canDisable && (
        <div className="pt-2 border-t border-default">
          <Button
            onClick={() => onDisableBusMapping(sessionId, profileId, deviceBus)}
            variant="tonal"
            tone="danger"
            size="sm"
          >
            <Unplug className={iconSm} />
            {t("detail.actions.disconnect")}
          </Button>
        </div>
      )}
    </div>
  );
}

// Connected app details sub-component
function AppDetails({ nodeId, sessions, openApps, onEvict }: { nodeId: string; sessions: ActiveSessionInfo[]; openApps?: AppInstanceInfo[]; onEvict: (sessionId: string, subscriberId: string) => void }) {
  const { t } = useTranslation("sessionManager");
  // Parse "app::${sessionId}::${subscriberId}"
  const parts = nodeId.split("::");
  const sessionId = parts[1];
  const subscriberId = parts[2];

  const session = sessions.find((s) => s.session_id === sessionId);
  const listener = session?.subscribers.find((l) => l.subscriber_id === subscriberId);
  const instance = openApps?.find((a) => a.instance_id === subscriberId);

  if (!listener) {
    return <p className="text-sm text-muted">{t("detail.appNotFound")}</p>;
  }

  const formatUptime = (seconds: number): string => {
    if (seconds < 60) return t("detail.uptime.secondsAgo", { count: seconds });
    if (seconds < 3600) return t("detail.uptime.minutesAgo", { count: Math.floor(seconds / 60) });
    return t("detail.uptime.hoursMinutesAgo", {
      hours: Math.floor(seconds / 3600),
      minutes: Math.floor((seconds % 3600) / 60),
    });
  };

  return (
    <div className="space-y-4">
      {/* App ID */}
      <div>
        <label className="text-xs text-muted uppercase tracking-wide">
          {t("detail.labels.appId")}
        </label>
        <p className="text-sm text-primary font-mono">
          {appNodeLabel(t, listener.app_name, instance?.display_id ?? listener.subscriber_id)}
        </p>
      </div>

      {/* Window */}
      <WindowField windowLabel={instance?.window_label} />

      {/* Session */}
      <div>
        <label className="text-xs text-muted uppercase tracking-wide">
          {t("detail.labels.session")}
        </label>
        <p className="text-sm text-primary font-mono break-all">
          {sessionId}
        </p>
      </div>

      {/* Active status */}
      <div>
        <label className="text-xs text-muted uppercase tracking-wide">
          {t("detail.labels.status")}
        </label>
        <div className="flex items-center gap-2">
          <span className={`inline-block w-2 h-2 rounded-full ${listener.is_active ? "bg-success-text" : "bg-text-muted"}`} />
          <p className={`text-sm ${listener.is_active ? "text-success" : "text-muted"}`}>
            {listener.is_active ? t("detail.values.active") : t("detail.values.inactive")}
          </p>
        </div>
      </div>

      {/* Registration time */}
      <div>
        <label className="text-xs text-muted uppercase tracking-wide">
          {t("detail.labels.registered")}
        </label>
        <p className="text-sm text-primary">
          {formatUptime(listener.registered_seconds_ago)}
        </p>
      </div>

      {/* Actions */}
      <div className="pt-2 border-t border-default">
        <label className="text-xs text-muted uppercase tracking-wide mb-2 block">
          {t("detail.labels.actions")}
        </label>
        <Button
          onClick={() => onEvict(sessionId, subscriberId)}
          variant="tonal"
          tone="danger"
          size="sm"
        >
          <UserMinus className={iconSm} />
          {t("detail.actions.remove")}
        </Button>
      </div>
    </div>
  );
}
