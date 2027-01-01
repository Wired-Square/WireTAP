// Copyright 2026 Wired Square Pty Ltd

//! A UDS message as the decoded stream carries it.

use serde::Serialize;
pub use wiretap_analysis::diagnostics::DecodedUdsRecord;
use wiretap_analysis::diagnostics::Exchange;
use wslib_uds::Observed;

use crate::decoder::uds::UdsMessage;

/// One UDS message a tunnel finished, decoded. It rides the frame that finished it.
// Fields are in key order, as in `ws::decoded`.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DecodedUdsMessage {
    /// The `[frame.can.<key>]` that declares the tunnel.
    pub channel: String,
    /// Null for an ECU message that answered no open request.
    pub exchange: Option<Exchange>,
    pub node: Option<String>,
    pub peer_id: u32,
    /// What the request and its answer decoded to, request first.
    pub records: Vec<DecodedUdsRecord>,
    pub request_id: u32,
    pub unsolicited: Option<Vec<u8>>,
}

impl From<UdsMessage> for DecodedUdsMessage {
    fn from(UdsMessage { channel, observed, records }: UdsMessage) -> Self {
        let (exchange, unsolicited) = match observed {
            Observed::Transaction(transaction) => (Some(Exchange::of(transaction)), None),
            Observed::Unsolicited { response, .. } => (None, Some(response)),
        };
        Self {
            channel: channel.key.clone(),
            exchange,
            node: channel.node.clone(),
            peer_id: channel.peer_id,
            records,
            request_id: channel.request_id,
            unsolicited,
        }
    }
}
