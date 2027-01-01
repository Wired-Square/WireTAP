// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { FlowDirection } from "./FlowDirection";
import type { SignalRef } from "./SignalRef";

/**
 * `[…device.battery]`: where each reading is. `power` is used before `voltage`
 * and `current` where all three are given. The energies are running totals,
 * never ones that reset each day.
 */
export type DeviceBattery = { level?: SignalRef | null, voltage?: SignalRef | null, current?: SignalRef | null, power?: SignalRef | null, 
/**
 * What a positive `current` or `power` means.
 */
positive?: FlowDirection | null, 
/**
 * All the energy put into the battery, wherever it came from.
 */
charged?: SignalRef | null, 
/**
 * All the energy taken out of it.
 */
discharged?: SignalRef | null, 
/**
 * The part of `charged` that came from the grid: inside it, so never added
 * to it.
 */
chargedFromGrid?: SignalRef | null, 
/**
 * As `charged_from_grid`, from this device's own solar.
 */
chargedFromSolar?: SignalRef | null, };
