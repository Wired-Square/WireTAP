// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { CommandWrite } from "./CommandWrite";

/**
 * One step: signals of one frame, written as one request.
 */
export type CommandStep = { frame?: string | null, writes: Array<CommandWrite>, 
/**
 * What else the file has here, which stops the command, as on a
 * [`SignalRef`].
 */
unknownKeys?: Array<string>, };
