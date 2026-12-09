// Generated from the Rust serde types by `npm run gen:types`. Do not edit.
import type { IsoTpTapNotice } from "./IsoTpTapNotice";
import type { UdsExchange } from "./UdsExchange";

export type UdsTranscript = { exchanges: Array<UdsExchange>, 
/**
 * ECU messages that answer no open request.
 */
unsolicited: Array<Array<number>>, notices: Array<IsoTpTapNotice>, };
