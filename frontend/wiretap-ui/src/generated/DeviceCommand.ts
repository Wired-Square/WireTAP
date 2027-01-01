// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { CommandStep } from "./CommandStep";

/**
 * One `[…device.command.<name>]`: its steps, sent in order.
 */
export type DeviceCommand = { steps: Array<CommandStep>, 
/**
 * What else the file has here, which stops the command, as on a
 * [`SignalRef`].
 */
unknownKeys?: Array<string>, };
