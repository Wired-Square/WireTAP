// Generated from the Rust serde types by `npm run gen:types`. Do not edit.

export type IsoTpNoticeKind = { "kind": "outOfSequence", expected: number, received: number, } | { "kind": "truncated", needed: number, carried: number, } | { "kind": "superseded" } | { "kind": "timedOut", gapUs: number, } | { "kind": "overflow" } | { "kind": "wait" } | { "kind": "tooManyWaits" } | { "kind": "reservedFlowStatus", status: number, } | { "kind": "tooLong", len: number, } | { "kind": "resynchronised", skipped: number, };
