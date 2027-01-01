// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { SignalRef } from "./SignalRef";

/**
 * One `[[ …device.solar ]]`: where each of an input's readings is. `power` is
 * used before `voltage` and `current` where all three are given.
 */
export type DeviceSolar = { level?: SignalRef | null, voltage?: SignalRef | null, current?: SignalRef | null, power?: SignalRef | null, 
/**
 * The energy this input has made, a running total: a part of
 * [`Device::solar_total`] where that is given, so never added to it.
 */
generated?: SignalRef | null, };
