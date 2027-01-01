// Copyright 2026 Wired Square Pty Ltd

//! The ISO-TP tunnels a catalogue declares. Those carrying UDS have
//! their frames read as `uds_traffic` reads a capture, and each message decoded
//! through the catalogue's `[frame.uds.<key>]` frames.

use std::collections::hash_map::Entry;
use std::collections::HashMap;
use std::sync::Arc;

use wiretap_analysis::diagnostics::{
    answer, decode_records, uds_channels, ConversationReader, DecodedUdsRecord, Heard,
};
use wslib_isotp::TimedFrame;
use wslib_uds::Observed;
use wslib_wiretap_catalogue::{Catalogue, IsoTpChannel, IsoTpTunnelPayload, UdsSide};

use super::RawFrame;

#[derive(Default)]
pub(crate) struct UdsTunnels {
    channels: Vec<Arc<IsoTpChannel>>,
    /// The UDS channels sending on each `(id, extended)`, request and peer ids
    /// alike; none on the ids of a tunnel with another payload.
    by_id: HashMap<(u32, bool), Vec<usize>>,
    /// One per bus and channel: the same ids on two buses are two conversations.
    readers: HashMap<(u8, usize), ConversationReader>,
}

/// A finished exchange, or an answer no open request was waiting for.
pub(crate) struct UdsHeard {
    channel: Arc<IsoTpChannel>,
    observed: Observed,
}

#[derive(Debug)]
pub struct UdsMessage {
    pub channel: Arc<IsoTpChannel>,
    pub observed: Observed,
    /// What the request and its answer decoded to, request first.
    pub records: Vec<DecodedUdsRecord>,
}

impl UdsTunnels {
    pub fn new(catalogue: &Catalogue) -> Self {
        let channels: Vec<_> = uds_channels(catalogue).into_iter().map(Arc::new).collect();
        let mut by_id: HashMap<(u32, bool), Vec<usize>> = HashMap::new();
        for (i, c) in channels.iter().enumerate() {
            for id in [c.request_id, c.peer_id] {
                by_id.entry((id, c.extended)).or_default().push(i);
            }
        }
        for c in catalogue.isotp_channels().iter().filter(|c| c.carries != IsoTpTunnelPayload::Uds) {
            for id in [c.request_id, c.peer_id].into_iter().chain(c.functional_id) {
                by_id.entry((id, c.extended)).or_default();
            }
        }
        Self { channels, by_id, readers: HashMap::new() }
    }

    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }

    pub fn carries(&self, frame: &RawFrame) -> bool {
        self.by_id.contains_key(&(frame.frame_id, frame.is_extended))
    }

    pub fn feed(&mut self, frame: &RawFrame) -> Vec<UdsHeard> {
        if frame.protocol != "can" || frame.is_rtr {
            return Vec::new();
        }
        let Some(indices) = self.by_id.get(&(frame.frame_id, frame.is_extended)) else {
            return Vec::new();
        };
        let timed = TimedFrame {
            id: frame.frame_id,
            extended: frame.is_extended,
            data: frame.bytes.to_vec(),
            at_us: frame.timestamp_us,
        };
        let mut heard = Vec::new();
        for &i in indices {
            let channel = &self.channels[i];
            let reader = match self.readers.entry((frame.bus, i)) {
                Entry::Occupied(e) => e.into_mut(),
                Entry::Vacant(e) => match ConversationReader::new(channel.tap_config()) {
                    Ok(reader) => e.insert(reader),
                    Err(_) => continue,
                },
            };
            heard.extend(reader.push(&timed).into_iter().filter_map(|h| match h {
                Heard::Observed(observed) => Some(UdsHeard { channel: channel.clone(), observed }),
                Heard::Notice(_) => None,
            }));
        }
        heard
    }

    pub fn gap(&mut self) {
        self.readers.clear();
    }
}

pub(crate) fn decode(catalogue: &Catalogue, UdsHeard { channel, observed }: UdsHeard) -> UdsMessage {
    let node = channel.node.as_deref();
    let records = match &observed {
        Observed::Transaction(transaction) => {
            let mut records = decode_records(catalogue, node, UdsSide::Request, &transaction.request);
            if let Some(response) = answer(transaction) {
                records.extend(decode_records(catalogue, node, UdsSide::Response, response));
            }
            records
        }
        Observed::Unsolicited { response, .. } => decode_records(catalogue, node, UdsSide::Response, response),
    };
    UdsMessage { channel, observed, records }
}
