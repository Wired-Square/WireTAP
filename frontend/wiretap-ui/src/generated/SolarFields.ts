// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { SignalRef } from "./SignalRef";

/**
 * One solar input, for [`super::EditOp::SetDeviceSolar`]: a battery's readings
 * without `positive`, which the op removes, as solar flows one way.
 */
export type SolarFields = { level?: SignalRef | null, voltage?: SignalRef | null, current?: SignalRef | null, power?: SignalRef | null, };
