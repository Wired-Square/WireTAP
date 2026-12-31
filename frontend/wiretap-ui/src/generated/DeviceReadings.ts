// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { FlowDirection } from "./FlowDirection";
import type { SignalRef } from "./SignalRef";

/**
 * `[device.battery]` or one `[[ device.solar ]]`: where each reading is. `power`
 * is used before `voltage` and `current` where all three are given.
 */
export type DeviceReadings = { level?: SignalRef | null, voltage?: SignalRef | null, current?: SignalRef | null, power?: SignalRef | null, 
/**
 * What a positive `current` or `power` means.
 */
positive?: FlowDirection | null, };
