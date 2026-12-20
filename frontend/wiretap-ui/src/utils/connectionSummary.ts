// src/utils/connectionSummary.ts
//
// A device's connection as one short line — the settings a user would change on a
// running session — for a row that has no room for the full form.

import type { TFunction } from "i18next";
import type { ConnectionDefaults } from "../api/deviceKinds";

type Connection = Record<string, unknown>;

export interface ConnectionSummary {
  details: string[];
  /** `null` for a kind that never acknowledges on the bus, or cannot be told not to. */
  listenOnly: boolean | null;
}

/** The saved connection over the kind's defaults, a blank field reading as unset. */
export function withDefaults(connection: object | undefined, defaults: ConnectionDefaults): Connection {
  const set = Object.entries(connection ?? {}).filter(([, v]) => v !== "" && v != null);
  return { ...defaults, ...Object.fromEntries(set) };
}

export function formatBitrate(value: unknown): string | null {
  const bps = Number(value);
  if (!value || !Number.isFinite(bps) || bps <= 0) return null;
  return bps >= 1_000_000 ? `${bps / 1_000_000} Mbit/s` : `${bps / 1000} Kbit/s`;
}

const PARITY_LETTER: Record<string, string> = { none: "N", even: "E", odd: "O", mark: "M", space: "S" };

function serialLine(c: Connection): string {
  const framing = `${c.data_bits ?? 8}${PARITY_LETTER[String(c.parity ?? "none")] ?? "?"}${c.stop_bits ?? 1}`;
  return `${c.baud_rate} ${framing}`;
}

function canRates(c: Connection): string[] {
  const nominal = formatBitrate(c.bitrate);
  const data = c.enable_fd ? formatBitrate(c.data_bitrate) : null;
  return [nominal, data && `FD ${data}`].filter((s): s is string => !!s);
}

function hostPort(c: Connection): string | null {
  if (!c.host) return null;
  return c.port ? `${c.host}:${c.port}` : String(c.host);
}

function present(...parts: unknown[]): string[] {
  return parts.filter((p): p is string => typeof p === "string" && p !== "");
}

const VIRTUAL_TRAFFIC: Record<string, string> = { can: "CAN", canfd: "CAN FD", modbus: "Modbus", serial: "Serial" };

interface VirtualInterface {
  signal_generator?: boolean;
  frame_rate_hz?: number | string;
}

function virtualDetails(c: Connection, defaults: ConnectionDefaults, t: TFunction): string[] {
  const interfaces = (Array.isArray(c.interfaces) ? c.interfaces : []) as VirtualInterface[];
  const defaultRate = (defaults.interfaces as VirtualInterface[] | undefined)?.[0]?.frame_rate_hz ?? 10;
  const rates = new Set(
    interfaces.filter((i) => i.signal_generator !== false).map((i) => Number(i.frame_rate_hz || defaultRate)),
  );
  const rate =
    rates.size === 0 ? t("session.summary.generatorOff")
    : rates.size === 1 ? `${[...rates][0]} Hz`
    : t("session.summary.ratesMixed");
  return present(VIRTUAL_TRAFFIC[String(c.traffic_type)], t("session.summary.buses", { count: interfaces.length }), rate);
}

export function summariseConnection(
  kind: string,
  connection: object | undefined,
  defaults: ConnectionDefaults,
  t: TFunction,
): ConnectionSummary {
  const c = withDefaults(connection, defaults);
  switch (kind) {
    case "gs_usb":
      return { details: canRates(c), listenOnly: c.listen_only !== false };
    case "slcan":
      return { details: present(c.port, ...canRates(c)), listenOnly: c.silent_mode !== false };
    case "socketcan":
      return { details: present(c.interface, ...canRates(c)), listenOnly: null };
    case "gvret_usb":
      return { details: present(c.port, c.baud_rate && String(c.baud_rate)), listenOnly: null };
    case "serial":
      return { details: present(c.port, serialLine(c)), listenOnly: null };
    case "modbus_tcp":
      return {
        details: present(hostPort(c), t("session.summary.unit", { unit: c.unit_id })),
        listenOnly: null,
      };
    case "wiretap":
      return { details: present(c.url, c.database), listenOnly: null };
    case "virtual":
      return { details: virtualDetails(c, defaults, t), listenOnly: null };
    default:
      return { details: present(hostPort(c)), listenOnly: null };
  }
}
