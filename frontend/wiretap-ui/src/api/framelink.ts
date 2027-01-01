// src/api/framelink.ts
//
// FrameLink device API wrappers.

import { invoke } from "@tauri-apps/api/core";

export interface ProbeInterface {
  index: number;
  /** `IFACE_*` in `generated/framelinkNames`. */
  iface_type: number;
  name: string;
  /** Human-readable interface type name from the protocol library. */
  type_name: string;
}

export interface FrameLinkProbeResult {
  device_id: string | null;
  board_name: string | null;
  board_revision: string | null;
  interfaces: ProbeInterface[];
}

/** Probe a FrameLink device and return its interfaces. */
export async function framelinkProbeDevice(
  host: string,
  port: number,
  timeout?: number,
): Promise<FrameLinkProbeResult> {
  return invoke("framelink_probe_device", { host, port, timeout });
}

// ============================================================================
// Signal Types
// ============================================================================

export interface SignalDescriptor {
  signal_id: number;
  name: string;
  group: string;
  unit: string;
  /** Dataflow role (`ROLE_*`). */
  role: number;
  /** Quantity (`QTY_*`, bit 7 = per-second modifier). */
  quantity: number;
  /** Aspect (`ASPECT_*`). */
  aspect: number;
  /** numeric_key → label (for enum signals) */
  enum_values: Record<string, string>;
  writable: boolean;
  persistable: boolean;
  value: number;
  formatted_value: string;
  /** `IFACE_*` in `generated/framelinkNames`. */
  iface_type: number;
}

// ============================================================================
// Signal API
// ============================================================================

/** Read all device signals for a given interface, enriched with board def metadata. */
export async function framelinkGetInterfaceSignals(
  deviceId: string,
  ifaceIndex: number,
  timeout?: number,
): Promise<SignalDescriptor[]> {
  return invoke("framelink_get_interface_signals", {
    device_id: deviceId,
    iface_index: ifaceIndex,
    timeout,
  });
}

/** Write a device signal value, with optional persist. */
export async function framelinkWriteSignal(
  deviceId: string,
  signalId: number,
  value: number,
  persist: boolean,
  timeout?: number,
): Promise<void> {
  return invoke("framelink_write_signal", {
    device_id: deviceId,
    signal_id: signalId,
    value,
    persist,
    timeout,
  });
}
