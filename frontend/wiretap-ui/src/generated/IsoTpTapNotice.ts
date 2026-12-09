// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { IsoTpNoticeKind } from "./IsoTpNoticeKind";
import type { IsoTpSide } from "./IsoTpSide";

/**
 * Something the tap saw go wrong, or that a reader of the conversation
 * should know.
 */
export type IsoTpTapNotice = { 
/**
 * The side sending the message it concerns.
 */
side: IsoTpSide, 
/**
 * The time of the frame that showed it.
 */
atUs: number, 
/**
 * Serialised as `notice`, since a [`TapEvent`] carrying it takes `kind`.
 */
notice: IsoTpNoticeKind, };
