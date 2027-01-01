// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { MeterDirection } from "./MeterDirection";
import type { SignalRef } from "./SignalRef";

/**
 * One `[[ …device.meter ]]`: where each of a meter's readings is, on a device of
 * any kind. `voltage` and `current` never stand in for `power`.
 */
export type DeviceMeter = { 
/**
 * Which meter it is, needed and unique on a device with several.
 */
name?: string | null, 
/**
 * Active power.
 */
power?: SignalRef | null, 
/**
 * The energy that has flowed into what is measured: a running total, never
 * one that resets each day.
 */
imported?: SignalRef | null, 
/**
 * As `imported`, out of what is measured.
 */
exported?: SignalRef | null, voltage?: SignalRef | null, current?: SignalRef | null, frequency?: SignalRef | null, 
/**
 * What a positive `power` means. Left out with an unsigned `power`, it is
 * importing; a signed one needs it.
 */
positive?: MeterDirection | null, };
