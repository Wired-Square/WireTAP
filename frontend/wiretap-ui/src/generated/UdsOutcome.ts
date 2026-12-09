// Generated from the Rust serde types by `npm run gen:types`. Do not edit.

export type UdsOutcome = { "kind": "answered", response: Array<number>, latencyUs: number, } | { "kind": "malformed", response: Array<number>, latencyUs: number, } | { "kind": "suppressed" } | { "kind": "superseded" } | { "kind": "timedOut" } | { "kind": "unfinished" };
