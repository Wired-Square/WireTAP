// Copyright 2026 Wired Square Pty Ltd

//! The ISO-TP tunnels a session's catalogue declares to carry UDS: their frames
//! read as `uds_traffic` reads a capture, and each message decoded through the
//! catalogue's `[frame.uds.<key>]` frames.

use std::collections::hash_map::Entry;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde::Serialize;
use wiretap_analysis::diagnostics::{ConversationReader, Exchange, Heard};
use wslib_isotp::TimedFrame;
use wslib_uds::{Observed, Outcome};
use wslib_wiretap_catalogue::decode::{decode_frame, FrameDecode};
use wslib_wiretap_catalogue::{Catalogue, Frame, IsoTpChannel, IsoTpTunnelPayload, UdsSide};

use super::decoded::DecodedSignalValue;
use crate::io::FrameMessage;

#[derive(Default)]
pub(crate) struct UdsTunnels {
    channels: Vec<Arc<IsoTpChannel>>,
    /// The channels sending on each `(id, extended)`, request and peer ids alike.
    by_id: HashMap<(u32, bool), Vec<usize>>,
    /// One per bus and channel: the same ids on two buses are two conversations.
    readers: Mutex<HashMap<(u8, usize), ConversationReader>>,
}

/// A finished exchange, or an answer no open request was waiting for.
pub(crate) struct UdsHeard {
    channel: Arc<IsoTpChannel>,
    observed: Observed,
}

impl UdsTunnels {
    pub fn new(catalog: &Catalogue) -> Self {
        let channels: Vec<_> = catalog
            .isotp_channels()
            .into_iter()
            .filter(|c| c.carries == IsoTpTunnelPayload::Uds)
            .map(Arc::new)
            .collect();
        let mut by_id: HashMap<(u32, bool), Vec<usize>> = HashMap::new();
        for (i, c) in channels.iter().enumerate() {
            for id in [c.request_id, c.peer_id] {
                by_id.entry((id, c.extended)).or_default().push(i);
            }
        }
        Self {
            channels,
            by_id,
            readers: Mutex::default(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.channels.is_empty()
    }

    pub fn feed(&self, frame: &FrameMessage) -> Vec<UdsHeard> {
        if frame.protocol != "can" || frame.is_rtr {
            return Vec::new();
        }
        let Some(indices) = self.by_id.get(&(frame.frame_id, frame.is_extended)) else {
            return Vec::new();
        };
        let Ok(mut readers) = self.readers.lock() else {
            return Vec::new();
        };
        let timed = TimedFrame {
            id: frame.frame_id,
            extended: frame.is_extended,
            data: frame.bytes.clone(),
            at_us: frame.timestamp_us,
        };
        let mut heard = Vec::new();
        for &i in indices {
            let channel = &self.channels[i];
            let reader = match readers.entry((frame.bus, i)) {
                Entry::Occupied(e) => e.into_mut(),
                Entry::Vacant(e) => match ConversationReader::new(channel.tap_config()) {
                    Ok(reader) => e.insert(reader),
                    Err(_) => continue,
                },
            };
            heard.extend(reader.push(&timed).into_iter().filter_map(|h| match h {
                Heard::Observed(observed) => Some(UdsHeard {
                    channel: channel.clone(),
                    observed,
                }),
                Heard::Notice(_) => None,
            }));
        }
        heard
    }

    pub fn reset(&self) {
        if let Ok(mut readers) = self.readers.lock() {
            readers.clear();
        }
    }
}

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

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DecodedUdsRecord {
    /// The `[frame.uds.<key>]` it decoded through.
    pub frame: String,
    pub name: Option<String>,
    /// Which message of the exchange carried it.
    pub side: UdsSide,
    pub signals: Vec<DecodedSignalValue>,
}

pub(crate) fn decode(catalog: &Catalogue, heard: &UdsHeard) -> DecodedUdsMessage {
    let channel = &heard.channel;
    let node = channel.node.as_deref();
    let (exchange, unsolicited, records) = match &heard.observed {
        Observed::Transaction(transaction) => {
            let mut records = decode_records(catalog, node, UdsSide::Request, &transaction.request);
            if let Outcome::Answered { response, .. } = &transaction.outcome {
                records.extend(decode_records(catalog, node, UdsSide::Response, response));
            }
            (Some(Exchange::of(transaction.clone())), None, records)
        }
        Observed::Unsolicited { response, .. } => (
            None,
            Some(response.clone()),
            decode_records(catalog, node, UdsSide::Response, response),
        ),
    };
    DecodedUdsMessage {
        channel: channel.key.clone(),
        exchange,
        node: channel.node.clone(),
        peer_id: channel.peer_id,
        records,
        request_id: channel.request_id,
        unsolicited,
    }
}

/// A read of several DIDs splits into a record per DID; any other message is
/// one frame's, when the catalogue names it and it carries data.
fn decode_records(
    catalog: &Catalogue,
    node: Option<&str>,
    side: UdsSide,
    message: &[u8],
) -> Vec<DecodedUdsRecord> {
    let record = |frame: &Frame, decoded: FrameDecode| DecodedUdsRecord {
        frame: frame.key.clone(),
        name: frame.name.clone(),
        side,
        signals: decoded
            .signals
            .into_iter()
            .map(DecodedSignalValue::from)
            .collect(),
    };
    match catalog
        .uds_did_read(node, message)
        .filter(|read| !read.records.is_empty())
    {
        Some(read) => read
            .records
            .into_iter()
            .map(|r| record(r.frame, r.decoded))
            .collect(),
        None => catalog
            .uds_frame(node, message)
            .filter(|(_, data)| !data.is_empty())
            .map(|(frame, data)| record(frame, decode_frame(catalog, frame, data)))
            .into_iter()
            .collect(),
    }
}
