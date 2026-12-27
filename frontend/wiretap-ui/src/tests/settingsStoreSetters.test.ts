// @vitest-environment jsdom

import { describe, it, expect, beforeEach, afterEach, vi } from "vitest";
import type { AppSettings } from "../settings/appSettings";

const saveSettings = vi.fn(async (_settings: AppSettings) => {});
const setWakeSettings = vi.fn(async () => {});
const setLogLevel = vi.fn(async () => {});
const setIOSScreenWake = vi.fn(async () => {});
vi.mock("../api", () => ({
  loadSettings: vi.fn(async () => ({
    config_path: "", decoder_dir: "", dump_dir: "", report_dir: "", io_profiles: [],
  })),
  saveSettings,
  validateDirectory: vi.fn(async () => ({ exists: true, writable: true })),
  setWakeSettings,
  setLogLevel,
}));
vi.mock("../utils/platform", async (original) => ({
  ...(await original<typeof import("../utils/platform")>()),
  setIOSScreenWake,
}));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));

const { useSettingsStore } = await import("../apps/settings/stores/settingsStore");

type Store = ReturnType<typeof useSettingsStore.getState>;

const SETTERS: { [K in keyof AppSettings]?: [value: AppSettings[K], act: (store: Store) => void] } = {
  default_read_profile: ["p1", (s) => s.setDefaultReadProfile("p1")],
  display_frame_id_format: ["decimal", (s) => s.setDisplayFrameIdFormat("decimal")],
  save_frame_id_format: ["decimal", (s) => s.setSaveFrameIdFormat("decimal")],
  display_time_format: ["delta-start", (s) => s.setDisplayTimeFormat("delta-start")],
  display_timezone: ["utc", (s) => s.setTimezone("utc")],
  signal_colour_low: ["#000001", (s) => s.setSignalColour("low", "#000001")],
  binary_one_colour: ["#000002", (s) => s.setBinaryOneColour("#000002")],
  binary_zero_colour: ["#000003", (s) => s.setBinaryZeroColour("#000003")],
  binary_unused_colour: ["#000004", (s) => s.setBinaryUnusedColour("#000004")],
  theme_mode: ["dark", (s) => s.setThemeMode("dark")],
  theme_accent_danger: ["#000005", (s) => s.setThemeColour("accentDanger", "#000005")],
  clear_captures_on_start: [false, (s) => s.setClearCapturesOnStart(false)],
  buffer_storage: ["elsewhere", (s) => s.setCaptureStorage("elsewhere")],
  discovery_history_buffer: [11, (s) => s.setDiscoveryHistorySize(11)],
  query_result_limit: [12, (s) => s.setQueryResultLimit(12)],
  graph_buffer_size: [13, (s) => s.setGraphBufferSize(13)],
  decoder_max_unmatched_frames: [14, (s) => s.setDecoderMaxUnmatchedFrames(14)],
  decoder_max_filtered_frames: [15, (s) => s.setDecoderMaxFilteredFrames(15)],
  decoder_max_decoded_frames: [16, (s) => s.setDecoderMaxDecodedFrames(16)],
  decoder_max_decoded_per_source: [17, (s) => s.setDecoderMaxDecodedPerSource(17)],
  transmit_max_history: [18, (s) => s.setTransmitMaxHistory(18)],
  default_frame_type: ["modbus", (s) => s.setDefaultFrameType("modbus")],
  prevent_idle_sleep: [false, (s) => s.setPreventIdleSleep(false)],
  keep_display_awake: [true, (s) => s.setKeepDisplayAwake(true)],
  log_level: ["debug", (s) => s.setLogLevel("debug")],
  telemetry_enabled: [true, (s) => s.setTelemetryEnabled(true)],
  telemetry_consent_given: [true, (s) => s.setTelemetryConsentGiven(true)],
  usage_analytics_enabled: [true, (s) => s.setUsageAnalyticsEnabled(true)],
  usage_analytics_consent_given: [true, (s) => s.setUsageAnalyticsConsentGiven(true)],
  modbus_max_register_errors: [19, (s) => s.setModbusMaxRegisterErrors(19)],
  smp_port: [20, (s) => s.setSmpPort(20)],
  language: ["xx-PS", (s) => s.setLanguage("xx-PS")],
  mcp_server_enabled: [true, (s) => s.setMcpServerEnabled(true)],
  mcp_allow_control: [true, (s) => s.setMcpAllowControl(true)],
  mcp_allow_session_control: [true, (s) => s.setMcpAllowSessionControl(true)],
  mcp_allow_catalog_write: [true, (s) => s.setMcpAllowCatalogWrite(true)],
  mcp_allow_catalog_modify: [true, (s) => s.setMcpAllowCatalogModify(true)],
  mcp_allow_dashboard_write: [true, (s) => s.setMcpAllowDashboardWrite(true)],
  mcp_allow_ui_control: [true, (s) => s.setMcpAllowUiControl(true)],
  mcp_server_port: [21, (s) => s.setMcpServerPort(21)],
  mcp_server_token: ["token", (s) => s.setMcpServerToken("token")],
};

const RESETS: [keyof AppSettings, change: (store: Store) => void, reset: (store: Store) => void][] = [
  ["signal_colour_low", (s) => s.setSignalColour("low", "#000001"), (s) => s.resetSignalColour("low")],
  ["binary_one_colour", (s) => s.setBinaryOneColour("#000001"), (s) => s.resetBinaryOneColour()],
  ["binary_zero_colour", (s) => s.setBinaryZeroColour("#000001"), (s) => s.resetBinaryZeroColour()],
  ["binary_unused_colour", (s) => s.setBinaryUnusedColour("#000001"), (s) => s.resetBinaryUnusedColour()],
  ["frame_editor_colours", (s) => s.setFrameEditorColour(0, "#000001"), (s) => s.resetFrameEditorColours()],
  ["theme_accent_danger", (s) => s.setThemeColour("accentDanger", "#000001"), (s) => s.resetThemeColours()],
];

describe("settings store setters", () => {
  let loaded: AppSettings;

  beforeEach(async () => {
    vi.useFakeTimers();
    await useSettingsStore.getState().loadSettings();
    loaded = useSettingsStore.getState().originalSettings!;
    vi.clearAllMocks();
  });

  afterEach(() => {
    vi.clearAllTimers();
    vi.useRealTimers();
  });

  it.each(Object.entries(SETTERS))("%s alone is saved, a second after its setter", async (key, [value, act]) => {
    act(useSettingsStore.getState());
    await vi.advanceTimersByTimeAsync(999);
    expect(saveSettings).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1);
    expect(saveSettings.mock.calls).toEqual([[{ ...loaded, [key]: value }]]);
    expect(loaded).not.toHaveProperty(key, value);
  });

  it.each(RESETS)("resetting %s saves its default", async (_key, change, reset) => {
    change(useSettingsStore.getState());
    await vi.advanceTimersByTimeAsync(1000);
    reset(useSettingsStore.getState());
    await vi.advanceTimersByTimeAsync(1000);
    expect(saveSettings).toHaveBeenCalledTimes(2);
    expect(saveSettings).toHaveBeenLastCalledWith(loaded);
  });

  it("changes within the delay are saved together", async () => {
    useSettingsStore.getState().setSmpPort(20);
    await vi.advanceTimersByTimeAsync(999);
    useSettingsStore.getState().setLanguage("xx-PS");
    await vi.advanceTimersByTimeAsync(1000);
    expect(saveSettings.mock.calls).toEqual([[{ ...loaded, smp_port: 20, language: "xx-PS" }]]);
  });

  it("the wake and log level setters reach the backend at once", () => {
    const store = useSettingsStore.getState();
    store.setPreventIdleSleep(false);
    expect(setWakeSettings).toHaveBeenLastCalledWith(false, loaded.keep_display_awake);
    store.setKeepDisplayAwake(true);
    expect(setWakeSettings).toHaveBeenLastCalledWith(false, true);
    expect(setIOSScreenWake).toHaveBeenLastCalledWith(true);
    store.setLogLevel("debug");
    expect(setLogLevel).toHaveBeenLastCalledWith("debug");
  });
});
