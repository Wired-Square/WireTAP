// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { FramingMode } from "./FramingMode";

export type FramingCandidate = { mode: FramingMode, confidence: number, notes: Array<string>, delimiter?: Array<number>, delimiterHex?: string, estimatedFrameCount: number, avgFrameLength: number, minFrameLength: number, maxFrameLength: number, };
