// src/components/SessionControls.tsx
//
// Shared session control components for top bars.
// Renders a fixed-width session chip plus a kebab (⋮) menu holding the session
// details and all actions (play/pause, speed, events, rename, pin, clear,
// disconnect). The chip width never changes as session state changes.

import { useState, useRef, useEffect } from "react";
import { useTranslation } from "react-i18next";
import type { TFunction } from "i18next";
import { Star, FileText, Play, Pause, Gauge, Flag, LogOut, Pencil, Pin, PinOff, Trash2, ArrowRightLeft, Power, Square, SlidersHorizontal } from "./icons";
import { iconSm } from "../styles/spacing";
import { sourceKindColours } from "../styles/colourTokens";
import type { IOProfile } from "../types/common";
import type { IOProfile as Device } from "../settings/appSettings";
import type { CaptureMetadata } from "../api/capture";
import type { BusSourceInfo } from "../utils/busFormat";
import { getIOKindLabel } from "../utils/ioKindLabel";
import { sessionStatus } from "../utils/sessionStatus";
import { isCaptureSession, useSessionStore } from "../stores/sessionStore";
import { openPanel } from "../utils/windowCommunication";
import { useDeviceEditorStore } from "../stores/deviceEditorStore";
import { useAllIOProfiles } from "../hooks/useAllIOProfiles";
import { useConnectionDefaults } from "../hooks/useConnectionDefaults";
import { summariseConnection } from "../utils/connectionSummary";
import { Badge } from "./Badge";
import { Button } from "./Button";
import { BusStatusBadges } from "./BusStatus";
import { Input } from "./forms";
import { Menu, MenuHeading, MenuItem, MenuSeparator, Popover, usePopover } from "./Menu";

// ============================================================================
// Activity dot - status dot that emits a sonar ripple whose cadence scales with
// the live frame-arrival rate (faster frames -> faster ripples; static when the
// session isn't running or the bus goes quiet).
// ============================================================================

/** Map a smoothed frames/sec rate to a ripple period (ms). Log-scaled because CAN
 *  rates span ~10-10000 fps; returns 0 when too slow to bother animating. */
function ripplePeriodMs(rate: number): number {
  const MIN = 3, MAX = 3000, SLOW = 1300, FAST = 320;
  if (rate < MIN) return 0;
  const t = Math.min(1, (Math.log(rate) - Math.log(MIN)) / (Math.log(MAX) - Math.log(MIN)));
  return SLOW + (FAST - SLOW) * t;
}

interface ActivityDotProps {
  sessionId?: string | null;
  /** Colour class(es) for the dot (carries animate-pulse for "starting"). */
  colourClass: string;
  /** Only ripple while the session is actively streaming. */
  active: boolean;
}

/** Status dot with a frame-rate-scaled sonar ripple. Isolated so only it re-renders
 *  as the live frame count ticks — not the whole SessionButton. */
function ActivityDot({ sessionId, colourClass, active }: ActivityDotProps) {
  const frameCount = useSessionStore((s) =>
    sessionId ? (s.sessions[sessionId]?.frameCount ?? 0) : 0,
  );

  const [periodMs, setPeriodMs] = useState(0);
  const prevCountRef = useRef(frameCount);
  const prevTimeRef = useRef(0);
  const idleTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  useEffect(() => {
    if (!active) {
      setPeriodMs(0);
      prevTimeRef.current = 0;
      return;
    }

    const now = performance.now();
    const delta = frameCount - prevCountRef.current;
    prevCountRef.current = frameCount;
    // Skip the first sample after going active (no prior timestamp to rate against).
    if (prevTimeRef.current && delta > 0) {
      setPeriodMs(ripplePeriodMs(delta / ((now - prevTimeRef.current) / 1000)));
    }
    prevTimeRef.current = now;

    // Re-arm idle decay: if no further frames arrive, stop rippling.
    if (idleTimerRef.current) clearTimeout(idleTimerRef.current);
    idleTimerRef.current = setTimeout(() => setPeriodMs(0), 1500);
    return () => clearTimeout(idleTimerRef.current ?? undefined);
  }, [frameCount, active]);

  if (!active || periodMs <= 0) {
    return <span className={`w-2 h-2 rounded-full flex-shrink-0 ${colourClass}`} />;
  }

  return (
    <span className="relative inline-flex flex-shrink-0 w-2 h-2">
      <span
        className={`activity-ripple absolute inset-0 rounded-full ${colourClass}`}
        style={{ animationDuration: `${periodMs}ms` }}
      />
      <span className={`relative w-2 h-2 rounded-full ${colourClass}`} />
    </span>
  );
}

// ============================================================================
// Session Button - displays current source with appropriate icon
// ============================================================================

export interface SessionButtonProps {
  /** Current IO profile/session ID */
  ioProfile: string | null;
  /** Available IO profiles */
  ioProfiles: IOProfile[];
  /** The session's device profile IDs, until the session reports its own */
  multiBusProfiles?: string[];
  /** Capture metadata (for capture display name) */
  captureMetadata?: CaptureMetadata | null;
  /** Default read profile ID (for star icon) */
  defaultReadProfileId?: string | null;
  /** Current session ID (e.g., "f_abc123") - displayed in nav bar */
  sessionId?: string | null;
  /** Current IO state (running, stopped, paused, error) - drives the status dot */
  ioState?: string | null;
  /** Click handler (opens the session menu, or the picker when no source) */
  onClick: () => void;
  /** Ref forwarded to the underlying button (used as the menu anchor) */
  buttonRef?: React.Ref<HTMLButtonElement>;
  /** Native tooltip text */
  title?: string;
  /** Whether the session is in capture replay mode */
  isCaptureMode?: boolean;
}

/** The saved profile a session was opened from. */
function useSourceProfile(ioProfiles: IOProfile[], sessionId: string | null): IOProfile | undefined {
  const profileId = useSessionStore((s) => (sessionId ? s.sessions[sessionId]?.originProfileIds[0] : undefined));
  return ioProfiles.find((p) => p.id === profileId);
}

export function SessionButton({
  ioProfile,
  ioProfiles,
  multiBusProfiles = [],
  captureMetadata,
  defaultReadProfileId,
  sessionId,
  ioState,
  onClick,
  buttonRef,
  title,
  isCaptureMode: isCaptureModeProp,
}: SessionButtonProps) {
  const { t } = useTranslation("common");
  const openedOnCapture = useSessionStore((s) => isCaptureSession(s, ioProfile));
  const sessionCaptureName = useSessionStore((s) => (ioProfile ? s.sessions[ioProfile]?.capture?.name : null));
  const isCaptureProfile = isCaptureModeProp ?? openedOnCapture;
  const originProfileIds = useSessionStore((s) => (ioProfile ? s.sessions[ioProfile]?.originProfileIds : undefined));
  const deviceIds = originProfileIds?.length ? originProfileIds : multiBusProfiles;
  const device = deviceIds.length === 1 ? ioProfiles.find((p) => p.id === deviceIds[0]) : undefined;

  // Never show as multi-bus when viewing a capture (capture takes precedence)
  const showAsMultiBus = !isCaptureProfile && deviceIds.length > 1;

  // Rust names a session's capture after the session until the user renames it.
  const captureName = captureMetadata?.name || sessionCaptureName;
  const captureIsUnnamed = !captureName || captureName === ioProfile;

  // Determine display name (capture takes precedence over multi-bus)
  let displayName: string;
  // Track whether sessionId is already shown in displayName (to avoid duplication)
  let sessionIdInDisplayName = false;
  if (isCaptureProfile && !(device && captureIsUnnamed)) {
    displayName = captureName || captureMetadata?.id || t("session.types.capture");
    sessionIdInDisplayName = true;
  } else if (showAsMultiBus) {
    // Multi-bus: show sessionId with profile count (e.g., "f_abc123 (2)")
    displayName = sessionId
      ? `${sessionId} (${deviceIds.length})`
      : t("session.multiBus", { profiles: deviceIds.length });
    sessionIdInDisplayName = !!sessionId;
  } else if (device) {
    displayName = device.name;
  } else if (ioProfile) {
    // No matching profile - ioProfile is the session ID (e.g., "t_8852db")
    displayName = ioProfile;
    sessionIdInDisplayName = true; // Don't show sessionId separately
  } else if (sessionId) {
    // A joined session the store has let go of names itself while it streams.
    displayName = sessionId;
    sessionIdInDisplayName = true;
  } else {
    displayName = t("session.noSource");
  }

  const isDefaultReader = !isCaptureProfile && !!device && device.id === defaultReadProfileId;

  const statusColour = ioState && ioProfile ? sessionStatus(ioState).dotColour : null;

  return (
    <Button
      ref={buttonRef}
      onClick={onClick}
      title={title}
    >
      {/* Capture / default-reader type icon (no icon for multi-bus or plain sources) */}
      {isCaptureProfile ? (
        <FileText className={`${iconSm} ${sourceKindColours.capture.text} flex-shrink-0`} />
      ) : isDefaultReader ? (
        <Star className={`${iconSm} text-amber flex-shrink-0`} fill="currentColor" />
      ) : null}
      {statusColour && (
        <ActivityDot sessionId={sessionId} colourClass={statusColour} active={ioState === "running"} />
      )}
      <span className="max-w-40 truncate">{displayName}</span>
      {sessionId && !sessionIdInDisplayName && (
        <span className="text-muted text-xs font-mono">{sessionId}</span>
      )}
    </Button>
  );
}

// ============================================================================
// Session details - derives the rows shown at the top of the kebab menu
// ============================================================================

interface InterfaceEntry {
  profile: Device;
  /** The session buses this device feeds; empty for a single-bus session. */
  buses: number[];
}

interface SessionDetails {
  statusLabel: { label: string; colour: string } | null;
  typeLabel: string;
  interfaceEntries: InterfaceEntry[];
}

function getSessionDetails({
  ioProfile,
  devices,
  selectedProfile,
  multiBusProfiles,
  ioState,
  outputBusToSource,
  isCaptureMode,
  t,
}: {
  ioProfile: string | null;
  /** Saved and ad-hoc devices: an interface row only for a device that can be edited. */
  devices: Device[];
  selectedProfile: IOProfile | undefined;
  multiBusProfiles: string[];
  ioState?: string | null;
  outputBusToSource?: Map<number, BusSourceInfo>;
  isCaptureMode: boolean;
  t: TFunction;
}): SessionDetails {
  const showAsMultiBus = !isCaptureMode && multiBusProfiles.length > 0;

  let statusLabel: SessionDetails["statusLabel"] = null;
  if (ioState && ioProfile) {
    const { label, textColour } = sessionStatus(ioState);
    statusLabel = { label, colour: textColour };
  }

  let typeLabel: string;
  if (isCaptureMode) typeLabel = t("session.types.capture");
  else if (showAsMultiBus) typeLabel = t("session.types.realtime");
  else if (selectedProfile?.kind) typeLabel = getIOKindLabel(selectedProfile.kind);
  else typeLabel = t("session.types.unknown");

  const interfaceEntries: InterfaceEntry[] = [];
  if (isCaptureMode) return { statusLabel, typeLabel, interfaceEntries };
  if (outputBusToSource && outputBusToSource.size > 0) {
    for (const [bus, info] of [...outputBusToSource.entries()].sort(([a], [b]) => a - b)) {
      const existing = interfaceEntries.find((e) => e.profile.id === info.profileId);
      if (existing) {
        existing.buses.push(bus);
        continue;
      }
      const profile = devices.find((p) => p.id === info.profileId);
      if (profile) interfaceEntries.push({ profile, buses: outputBusToSource.size > 1 ? [bus] : [] });
    }
  } else {
    const profile = devices.find((p) => p.id === selectedProfile?.id);
    if (profile) interfaceEntries.push({ profile, buses: [] });
  }

  return { statusLabel, typeLabel, interfaceEntries };
}

/** One device of the session: its settings at a glance, and the way into them. */
function InterfaceItem({ entry, onEdit }: { entry: InterfaceEntry; onEdit: () => void }) {
  const { t } = useTranslation("common");
  const { profile, buses } = entry;
  const { details, listenOnly } = summariseConnection(
    profile.kind,
    profile.connection,
    useConnectionDefaults(profile.kind),
    t,
  );
  const hint = [...buses.map((bus) => `bus${bus}`), getIOKindLabel(profile.kind), ...details].join(" · ");

  return (
    <MenuItem
      icon={<SlidersHorizontal />}
      hint={hint}
      onClick={onEdit}
      title={t("session.interfaceSettings", { name: profile.name })}
    >
      <span className="whitespace-normal break-words font-medium">{profile.name}</span>
      {listenOnly !== null && (
        <Badge
          size="sm"
          tone={listenOnly ? "primary" : "warning"}
          className="ml-1.5 align-middle"
          title={listenOnly ? t("session.listenOnlyHint") : t("session.acknowledgesHint")}
        >
          {listenOnly ? t("session.listenOnly") : t("session.acknowledges")}
        </Badge>
      )}
    </MenuItem>
  );
}

// ============================================================================
// IO Session Controls - session chip + kebab menu (details + all actions)
// ============================================================================

export interface IOSessionControlsProps {
  // Reader button props
  /** Current IO profile/session ID */
  ioProfile: string | null;
  /** Available IO profiles */
  ioProfiles: IOProfile[];
  /** Profile IDs when in multi-bus mode */
  multiBusProfiles?: string[];
  /** Capture metadata (for capture display name) */
  captureMetadata?: CaptureMetadata | null;
  /** Default read profile ID (for star icon) */
  defaultReadProfileId?: string | null;
  /** Current session ID (e.g., "f_abc123") - displayed in nav bar */
  sessionId?: string | null;
  /** Current IO state (running, stopped, paused, error) */
  ioState?: string | null;
  /** Number of unique frame IDs (shown in menu details) */
  frameCount?: number;
  /** Total number of frames seen (shown in menu details when available) */
  totalFrameCount?: number;
  /** Bus-to-source mapping for multi-bus details display */
  outputBusToSource?: Map<number, BusSourceInfo>;
  /** Click handler to open session picker */
  onOpenIoSessionPicker: () => void;

  // Speed props
  /** Current playback speed */
  speed?: number;
  /** Whether the reader supports speed control */
  supportsSpeed?: boolean;
  /** Click handler to open speed picker */
  onOpenSpeedPicker?: () => void;

  // Session action props
  /** Whether the session is actively streaming */
  isStreaming: boolean;
  /** Whether the session is paused */
  isPaused?: boolean;
  /** Whether the session is stopped but can be resumed */
  isStopped?: boolean;
  /** Play/resume the session */
  onPlay?: () => void;
  /** Pause the session */
  onPause?: () => void;
  /** Leave the session — this app detaches and reviews a capture snapshot; others keep streaming. */
  onLeave?: () => void;
  /** Stop the shared session — ALL connected apps switch to reviewing the capture. */
  onStop?: () => void;
  /** Destroy the session — ALL connected apps return to "No source". */
  onDestroy?: () => void;
  // Capture action props (shown when capture metadata is available)
  /** Whether the session is in capture replay mode (viewing stored capture data) */
  isCaptureMode?: boolean;
  /** Whether the current capture is persistent (pinned) */
  capturePersistent?: boolean;
  /** Called when user toggles capture pin */
  onToggleCapturePin?: () => void;
  /** Called when user renames the capture */
  onRenameCapture?: (newName: string) => void;

  // Clear capture props
  /** Called when user clicks clear/delete. If absent, item is hidden. */
  onClearCapture?: () => void;
  /** Whether the app has data that can be cleared (controls disabled state) */
  hasData?: boolean;
}

/**
 * Combined IO session controls: a fixed-width session chip plus a kebab (⋮)
 * menu. The chip opens the session picker; the kebab holds the session details
 * and every action (play/pause, speed, events, rename, pin, clear, disconnect).
 */
export function IOSessionControls({
  // Reader props
  ioProfile,
  ioProfiles,
  multiBusProfiles = [],
  captureMetadata,
  defaultReadProfileId,
  sessionId,
  ioState,
  frameCount,
  totalFrameCount,
  outputBusToSource,
  onOpenIoSessionPicker,
  // Speed props
  speed = 1,
  supportsSpeed = false,
  onOpenSpeedPicker,
  // Session action props
  isStreaming,
  isPaused = false,
  isStopped = false,
  onPlay,
  onPause,
  onLeave,
  onStop,
  onDestroy,
  // Capture action props
  isCaptureMode: isCaptureModeProp,
  capturePersistent = false,
  onToggleCapturePin,
  onRenameCapture,
  // Clear capture props
  onClearCapture,
  hasData = false,
}: IOSessionControlsProps) {
  const { t } = useTranslation("common");
  const openedOnCapture = useSessionStore((s) => isCaptureSession(s, ioProfile));
  const isCaptureMode = isCaptureModeProp ?? openedOnCapture;
  const hasSource = ioProfile !== null;

  // --- Rename popover state ---
  const [isRenaming, setIsRenaming] = useState(false);
  const [renameValue, setRenameValue] = useState("");
  const renameInputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (isRenaming && renameInputRef.current) {
      renameInputRef.current.focus();
      renameInputRef.current.select();
    }
  }, [isRenaming]);

  const startRename = () => {
    setRenameValue(captureMetadata?.name || ioProfile || "");
    setIsRenaming(true);
  };

  const commitRename = () => {
    if (!isRenaming) return;
    const trimmed = renameValue.trim();
    const currentName = captureMetadata?.name || "";
    if (trimmed && trimmed !== currentName && onRenameCapture) {
      onRenameCapture(trimmed);
    }
    setIsRenaming(false);
  };

  const cancelRename = () => setIsRenaming(false);

  const menu = usePopover();
  // Reconfiguring a device is app-agnostic — the backend does the work — so the
  // menu opens the shared dialog directly rather than routing through the app.
  const openDeviceSettings = useDeviceEditorStore((s) => s.open);
  const getSessionsForProfile = useSessionStore((s) => s.getSessionsForProfile);
  const devices = useAllIOProfiles();

  // --- Details + action visibility ---
  const selectedProfile = useSourceProfile(ioProfiles, ioProfile);
  const { statusLabel, typeLabel, interfaceEntries } = getSessionDetails({
    ioProfile,
    devices,
    selectedProfile,
    multiBusProfiles,
    ioState,
    outputBusToSource,
    isCaptureMode,
    t,
  });

  const showPlay = (isPaused || isStopped) && !!onPlay;
  const canPause = useSessionStore((s) => !!sessionId && !!s.sessions[sessionId]?.capabilities?.can_pause);
  const showPause = canPause && isStreaming && !isPaused && !!onPause;
  const showSpeed = hasSource && !!onOpenSpeedPicker;
  const showEvents = hasSource && !!sessionId;
  const showRename = !!captureMetadata?.id && !!onRenameCapture;
  const showPin = !!captureMetadata?.id && !!onToggleCapturePin;
  const showClear = !!onClearCapture && !!ioProfile && !(isCaptureMode && capturePersistent);
  const showLeave = hasSource && !!onLeave;
  const showStop = hasSource && !isCaptureMode && !!onStop;
  const showDestroy = hasSource && !!onDestroy;
  const changeSourceDisabled = isStreaming && !isCaptureMode;

  const speedLabel = speed === 1 ? "1x" : `${speed}x`;
  const clearLabel = isCaptureMode ? t("session.deleteCapture") : t("session.clearCapture");
  const detailRow = "flex items-center justify-between gap-3 mb-1";
  const detailKey = "text-muted";
  const detailVal = "font-medium text-primary";

  return (
    <div className="relative shrink-0 flex items-center gap-1">
      {/* Session chip — click opens the session menu (or the picker when no source) */}
      <SessionButton
        ioProfile={ioProfile}
        ioProfiles={ioProfiles}
        multiBusProfiles={multiBusProfiles}
        captureMetadata={captureMetadata}
        defaultReadProfileId={defaultReadProfileId}
        sessionId={sessionId}
        ioState={ioState}
        onClick={hasSource ? menu.toggle : onOpenIoSessionPicker}
        buttonRef={menu.trigger.ref}
        title={hasSource ? t("session.menu") : t("session.selectSource")}
        isCaptureMode={isCaptureMode}
      />
      <BusStatusBadges sessionId={sessionId} />

      {/* Rename popover: a click outside commits, as a blur did; Escape cancels */}
      <Popover open={isRenaming} onClose={commitRename} anchorRef={menu.trigger.ref} className="p-2">
        <Input
          ref={renameInputRef}
          type="text"
          value={renameValue}
          onChange={(e) => setRenameValue(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") commitRename();
            if (e.key === "Escape") {
              e.preventDefault();
              cancelRename();
            }
          }}
          className="w-48"
          placeholder={t("session.captureName")}
        />
      </Popover>

      <Menu {...menu.popover} className="max-w-80">
          {/* Details */}
          <div className="px-3 py-2 text-xs cursor-default">
            {statusLabel && (
              <div className={detailRow}>
                <span className={detailKey}>{t("session.state")}</span>
                <span className={`font-medium ${statusLabel.colour}`}>{statusLabel.label}</span>
              </div>
            )}
            <div className={detailRow}>
              <span className={detailKey}>{t("session.type")}</span>
              <span className={detailVal}>{typeLabel}</span>
            </div>
            {captureMetadata?.id && (
              <div className={detailRow}>
                <span className={detailKey}>{t("session.capture")}</span>
                <span className={`${detailVal} truncate max-w-40`}>
                  {captureMetadata.name || captureMetadata.id}
                </span>
              </div>
            )}
            {totalFrameCount != null && (
              <div className={detailRow}>
                <span className={detailKey}>{t("session.frames")}</span>
                <span className={detailVal}>{totalFrameCount.toLocaleString()}</span>
              </div>
            )}
            {frameCount != null && (
              <div className={detailRow}>
                <span className={detailKey}>{totalFrameCount != null ? t("session.unique") : t("session.frames")}</span>
                <span className={detailVal}>{frameCount.toLocaleString()}</span>
              </div>
            )}
          </div>

          {interfaceEntries.length > 0 && (
            <>
              <MenuSeparator />
              <MenuHeading>{t("session.interface", { count: interfaceEntries.length })}</MenuHeading>
              {interfaceEntries.map((entry) => (
                <InterfaceItem
                  key={entry.profile.id}
                  entry={entry}
                  onEdit={() => {
                    const holders = getSessionsForProfile(entry.profile.id).map((s) => s.id);
                    if (isStreaming && sessionId) holders.push(sessionId);
                    openDeviceSettings(entry.profile.id, [...new Set(holders)]);
                  }}
                />
              ))}
            </>
          )}

          <MenuSeparator />

          {/* Change source */}
          <MenuItem
            onClick={onOpenIoSessionPicker}
            disabled={changeSourceDisabled}
            icon={<ArrowRightLeft />}
            title={
              changeSourceDisabled
                ? canPause ? t("session.changeSourcePause") : t("session.changeSourceStop")
                : undefined
            }
          >
            {t("session.changeSource")}
          </MenuItem>

          {/* Playback / capture actions */}
          {showPlay && (
            <MenuItem onClick={onPlay} icon={<Play />}>
              {isStopped && !openedOnCapture ? t("session.resumeIo") : t("playback.play")}
            </MenuItem>
          )}
          {showPause && (
            <MenuItem onClick={onPause} icon={<Pause />}>
              {t("playback.pause")}
            </MenuItem>
          )}
          {showSpeed && (
            <MenuItem
              onClick={onOpenSpeedPicker}
              disabled={!supportsSpeed}
              icon={<Gauge />}
              title={supportsSpeed ? undefined : t("session.speedUnavailable")}
            >
              <span className="flex-1">{t("session.speed")}</span>
              <span className="text-muted">{speedLabel}</span>
            </MenuItem>
          )}
          {showEvents && (
            <MenuItem
              onClick={() => {
                useSessionStore.getState().requestSessionJoin("events", sessionId);
                openPanel("events");
              }}
              icon={<Flag />}
            >
              {t("session.showEvents")}
            </MenuItem>
          )}
          {showRename && (
            <MenuItem onClick={startRename} icon={<Pencil />}>
              {t("session.renameCapture")}
            </MenuItem>
          )}
          {showPin && (
            <MenuItem onClick={onToggleCapturePin} icon={capturePersistent ? <Pin /> : <PinOff />}>
              {capturePersistent ? t("session.unpinCapture") : t("session.pinCapture")}
            </MenuItem>
          )}
          {showClear && (
            <MenuItem
              onClick={onClearCapture}
              disabled={!hasData}
              tone="danger"
              icon={<Trash2 />}
              title={clearLabel}
            >
              {clearLabel}
            </MenuItem>
          )}

          {/* Exit controls: Leave (this app) / Stop (all apps) / Destroy (all apps) */}
          {(showLeave || showStop || showDestroy) && <MenuSeparator />}
          {showLeave && (
            <MenuItem onClick={onLeave} tone="warning" icon={<LogOut />}>
              {isCaptureMode ? t("session.disconnect") : t("session.leave")}
            </MenuItem>
          )}
          {showStop && (
            <MenuItem
              onClick={onStop}
              tone="warning"
              icon={<Square />}
              title={t("session.stopTooltip")}
            >
              {t("session.stop")}
            </MenuItem>
          )}
          {showDestroy && (
            <MenuItem
              onClick={onDestroy}
              tone="danger"
              icon={<Power />}
              title={t("session.destroyTooltip")}
            >
              {t("session.destroy")}
            </MenuItem>
          )}
      </Menu>
    </div>
  );
}
