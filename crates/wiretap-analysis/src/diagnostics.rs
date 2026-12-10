//! UDS conversations read out of recorded CAN frames.

mod catalogued;

use std::collections::BTreeMap;

use serde::Serialize;
use wslib_isotp::{
    Addressing, IndistinctSides, IsoTpTap, Side, TapConfig, TapEvent, TapNotice, TimedFrame,
};
use wslib_uds::{
    identify, orient, Endpoint, Observed, Outcome, Safety, Sender, Timing, Tracker, Transaction,
    Unsettled,
};
use wslib_wiretap_catalogue::{Catalogue, IsoTpChannel};

pub use catalogued::{
    channel_between, decode_records, did_names, uds_channels, Catalogued, DecodedUdsRecord,
    NamedDtc,
};

use crate::source::{FrameSelection, FrameSource};

/// One request, what it asks for, and how it ended.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(rename = "UdsExchange"))]
#[serde(rename_all = "camelCase")]
pub struct Exchange {
    pub name: String,
    pub safety: Safety,
    /// The final answer's negative response code and its name, when it refused.
    pub negative: Option<String>,
    pub transaction: Transaction,
    /// Only when read with a catalogue.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub catalogued: Option<Catalogued>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(rename = "UdsTranscript"))]
#[serde(rename_all = "camelCase")]
pub struct Transcript {
    pub exchanges: Vec<Exchange>,
    /// ECU messages that answer no open request.
    pub unsolicited: Vec<Vec<u8>>,
    pub notices: Vec<TapNotice>,
}

/// A tester and its ECU on one bus, and what they said.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(rename = "UdsBusConversation"))]
#[serde(rename_all = "camelCase")]
pub struct Conversation {
    pub bus: u8,
    /// For a pair only the catalogue named, the evidence is counted from its
    /// transcript, and flow control is not counted.
    pub parties: wslib_uds::Conversation,
    pub transcript: Transcript,
    /// The catalogue's tunnel the pair talks on, when it declares one.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub channel: Option<UdsChannel>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct UdsChannel {
    /// The `[frame.can.<key>]` that declares the tunnel.
    pub key: String,
    pub node: Option<String>,
    /// Whether the traffic settled the pair too, or only the catalogue named it.
    pub detected: bool,
}

/// An id on one bus that exchanged UDS with no one partner settled.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(rename = "UdsUnsettledId"))]
#[serde(rename_all = "camelCase")]
pub struct UnsettledId {
    pub bus: u8,
    pub unsettled: Unsettled,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct UdsTraffic {
    pub conversations: Vec<Conversation>,
    pub unsettled: Vec<UnsettledId>,
}

/// The UDS conversations among a source's CAN frames, bus by bus. With a
/// catalogue, a pair talking on a tunnel it declares to carry UDS is read
/// whether or not detection settled it, and each exchange is named and decoded.
pub async fn uds_traffic<S: FrameSource>(
    source: &S,
    newest: Option<usize>,
    catalog: Option<&Catalogue>,
) -> Result<UdsTraffic, S::Error> {
    let frames = source.frames(&FrameSelection::default(), newest).await?;
    let mut by_bus: BTreeMap<u8, Vec<TimedFrame>> = BTreeMap::new();
    for f in frames.into_iter().filter(|f| f.protocol == "can") {
        by_bus.entry(f.frame.bus).or_default().push(TimedFrame {
            id: f.frame.key.frame_id,
            extended: f.frame.key.is_extended,
            data: f.frame.payload,
            at_us: f.frame.timestamp_us,
        });
    }
    let channels = catalog.map(uds_channels).unwrap_or_default();
    let mut traffic = UdsTraffic::default();
    for (bus, mut frames) in by_bus {
        frames.sort_by_key(|frame| frame.at_us);
        let found = orient(&frames, &Timing::default());
        let mut undetected: Vec<&IsoTpChannel> = channels.iter().collect();
        for parties in found.conversations {
            let channel = undetected
                .iter()
                .position(|c| {
                    (c.request_id, c.peer_id, c.extended)
                        == (parties.tester.id, parties.ecu.id, parties.extended)
                })
                .map(|i| undetected.swap_remove(i));
            let config = channel.map_or_else(|| parties.tap_config(&frames), |c| c.tap_config());
            // A pair `orient` settled always has distinct sides, as has a resolved tunnel.
            if let Ok(transcript) = transcribe(config, &frames) {
                traffic.conversations.push(Conversation {
                    bus,
                    parties,
                    transcript,
                    channel: channel.map(|c| UdsChannel::of(c, true)),
                });
            }
        }
        let mut declared = Vec::new();
        for channel in undetected {
            let Ok(transcript) = transcribe(channel.tap_config(), &frames) else {
                continue;
            };
            if transcript.exchanges.is_empty() && transcript.unsolicited.is_empty() {
                continue;
            }
            declared.extend([channel.request_id, channel.peer_id].map(|id| (id, channel.extended)));
            traffic.conversations.push(Conversation {
                bus,
                parties: declared_parties(channel, &transcript),
                transcript,
                channel: Some(UdsChannel::of(channel, false)),
            });
        }
        traffic.unsettled.extend(
            found
                .unsettled
                .into_iter()
                .filter(|u| !declared.contains(&(u.endpoint.id, u.extended)))
                .map(|unsettled| UnsettledId { bus, unsettled }),
        );
    }
    if let Some(catalog) = catalog {
        for conversation in &mut traffic.conversations {
            let node = conversation
                .channel
                .as_ref()
                .and_then(|c| c.node.as_deref());
            for exchange in &mut conversation.transcript.exchanges {
                let transaction = &exchange.transaction;
                exchange.catalogued = Some(Catalogued::of(
                    catalog,
                    node,
                    &transaction.request,
                    answer(transaction),
                ));
            }
        }
    }
    Ok(traffic)
}

impl UdsChannel {
    fn of(channel: &IsoTpChannel, detected: bool) -> Self {
        Self {
            key: channel.key.clone(),
            node: channel.node.clone(),
            detected,
        }
    }
}

/// A declared tunnel's tester and ECU, with the evidence its transcript gives.
fn declared_parties(channel: &IsoTpChannel, transcript: &Transcript) -> wslib_uds::Conversation {
    let (tester_byte, ecu_byte) = match channel.framing.addressing {
        Addressing::Normal => (None, None),
        Addressing::Extended { tx, rx } | Addressing::Mixed { tx, rx } => (Some(tx), Some(rx)),
    };
    let answered = transcript
        .exchanges
        .iter()
        .filter(|e| answer(&e.transaction).is_some());
    wslib_uds::Conversation {
        extended: channel.extended,
        tester: Endpoint {
            id: channel.request_id,
            address_byte: tester_byte,
        },
        ecu: Endpoint {
            id: channel.peer_id,
            address_byte: ecu_byte,
        },
        exchanges: answered.clone().count() as u32,
        negative: answered.filter(|e| e.negative.is_some()).count() as u32,
        pending: transcript
            .exchanges
            .iter()
            .map(|e| e.transaction.pending_responses)
            .sum(),
        flow_controlled_requests: 0,
        flow_controlled_responses: 0,
    }
}

/// The final answer, when the request had one.
pub fn answer(transaction: &Transaction) -> Option<&[u8]> {
    match &transaction.outcome {
        Outcome::Answered { response, .. } => Some(response),
        _ => None,
    }
}

/// Every request on `config`'s ids, in the order asked. `frames` is the whole
/// bus, since any frame's time can end a quiet message.
fn transcribe(config: TapConfig, frames: &[TimedFrame]) -> Result<Transcript, IndistinctSides> {
    let mut reader = ConversationReader::new(config)?;
    let mut transcript = Transcript::default();
    for heard in frames.iter().flat_map(|frame| reader.push(frame)) {
        match heard {
            Heard::Observed(seen) => transcript.record(seen),
            Heard::Notice(notice) => transcript.notices.push(notice),
        }
    }
    for seen in reader.finish() {
        transcript.record(seen);
    }
    Ok(transcript)
}

/// One tester and its ECU read frame by frame: side A of the tap is the tester.
#[derive(Debug)]
pub struct ConversationReader {
    tap: IsoTpTap,
    tracker: Tracker,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Heard {
    Observed(Observed),
    Notice(TapNotice),
}

impl ConversationReader {
    pub fn new(config: TapConfig) -> Result<Self, IndistinctSides> {
        Ok(Self {
            tap: IsoTpTap::new(config)?,
            tracker: Tracker::new(),
        })
    }

    pub fn push(&mut self, frame: &TimedFrame) -> Vec<Heard> {
        let mut heard = Vec::new();
        for event in self.tap.push(frame) {
            match event {
                TapEvent::Message(message) => {
                    let sender = match message.from {
                        Side::A => Sender::Tester,
                        Side::B => Sender::Ecu,
                    };
                    let seen = self
                        .tracker
                        .observe(sender, &message.data, message.last_at_us);
                    heard.extend(seen.into_iter().map(Heard::Observed));
                }
                TapEvent::Notice(notice) => heard.push(Heard::Notice(notice)),
            }
        }
        heard
    }

    /// Ends the requests still open, at the end of the frames.
    pub fn finish(&mut self) -> Vec<Observed> {
        self.tracker.finish()
    }
}

impl Transcript {
    fn record(&mut self, seen: Observed) {
        match seen {
            Observed::Transaction(transaction) => self.exchanges.push(Exchange::of(transaction)),
            Observed::Unsolicited { response, .. } => self.unsolicited.push(response),
        }
    }
}

impl Exchange {
    pub fn of(transaction: Transaction) -> Self {
        Self {
            name: identify(&transaction.request)
                .map(|identity| identity.to_string())
                .unwrap_or_default(),
            safety: Safety::of(&transaction.request),
            negative: answer(&transaction)
                .and_then(|response| catalogued::refusal_code(&transaction.request, response))
                .map(|code| code.to_string()),
            transaction,
            catalogued: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::Future;
    use std::task::{Context, Poll, Waker};
    use wslib_isotp::testing::{Conversation as Talk, Responder};
    use wslib_isotp::Framing;
    use wslib_uds::sid;
    use wslib_uds::testing::{Did, Ecu};

    const TESTER: u32 = 0x7E0;
    const ECU: u32 = 0x7E8;
    const VIN: &[u8; 17] = b"5YJ3E1EA7KF000001";

    const START_US: u64 = 1_700_000_000_000_000;

    fn bench_conversation() -> Vec<TimedFrame> {
        let mut ecu = Ecu::new()
            .with_did(0xF190, Did::readable(VIN.to_vec()))
            .with_did(0x0407, Did::readable([0x12, 0x34]))
            .with_pending(sid::READ_DATA_BY_IDENTIFIER, 1);
        let responder = Responder::new(Framing::default(), move |request: &[u8]| {
            ecu.answer(request)
        });
        let mut talk = Talk::new(TESTER, ECU, false, START_US, responder);
        talk.exchange(&[0x3E, 0x00]);
        talk.exchange(&[0x22, 0xF1, 0x90]);
        talk.exchange(&[0x22, 0x04, 0x07]);
        talk.exchange(&[0x22, 0xBE, 0xEF]);
        talk.exchange(&[0x3E, 0x80]);
        talk.into_frames()
    }

    fn with_periodic_traffic(mut frames: Vec<TimedFrame>) -> Vec<TimedFrame> {
        let periodic: Vec<TimedFrame> = (0..40u64)
            .map(|n| TimedFrame {
                id: 0x132,
                extended: false,
                data: vec![0x10, n as u8, 0x21, 0x30, 0, 0, 0, n as u8],
                at_us: START_US + 500 + n * 700,
            })
            .collect();
        frames.extend(periodic);
        frames.sort_by_key(|frame| frame.at_us);
        frames
    }

    fn traffic_on(bus: u8, frames: Vec<TimedFrame>) -> UdsTraffic {
        read_with(&source_of(bus, frames), None)
    }

    fn source_of(bus: u8, frames: Vec<TimedFrame>) -> crate::source::MemorySource {
        let mut source = crate::source::MemorySource::default();
        for frame in frames {
            source.push_at("can", bus, frame.id, frame.extended, frame.at_us, frame.data);
        }
        source
    }

    fn read(source: &crate::source::MemorySource) -> UdsTraffic {
        read_with(source, None)
    }

    fn read_with(source: &crate::source::MemorySource, catalog: Option<&Catalogue>) -> UdsTraffic {
        let reading = std::pin::pin!(uds_traffic(source, None, catalog));
        let Poll::Ready(Ok(traffic)) = reading.poll(&mut Context::from_waker(Waker::noop())) else {
            panic!("a memory source answers at once");
        };
        traffic
    }

    fn only_conversation(traffic: &UdsTraffic) -> &super::Conversation {
        assert_eq!(traffic.unsettled, []);
        let [conversation] = &traffic.conversations[..] else {
            panic!("one conversation, got {traffic:?}");
        };
        conversation
    }

    fn endpoint(id: u32) -> Endpoint {
        Endpoint {
            id,
            address_byte: None,
        }
    }

    #[test]
    fn a_transcript_names_each_request_and_how_it_ended() {
        let traffic = traffic_on(0, with_periodic_traffic(bench_conversation()));
        let transcript = &only_conversation(&traffic).transcript;
        let told: Vec<(&str, Safety, u32, Option<&[u8]>)> = transcript
            .exchanges
            .iter()
            .map(|exchange| {
                let response = match &exchange.transaction.outcome {
                    Outcome::Answered { response, .. } => Some(response.as_slice()),
                    Outcome::Suppressed => None,
                    other => panic!("unexpected outcome {other:?}"),
                };
                (
                    exchange.name.as_str(),
                    exchange.safety,
                    exchange.transaction.pending_responses,
                    response,
                )
            })
            .collect();
        let vin_reply = [&[0x62, 0xF1, 0x90][..], VIN].concat();
        assert_eq!(
            told,
            [
                (
                    "TesterPresent",
                    Safety::ReadOnly,
                    0,
                    Some(&[0x7E, 0x00][..])
                ),
                (
                    "ReadDataByIdentifier DID 0xF190",
                    Safety::ReadOnly,
                    1,
                    Some(&vin_reply[..])
                ),
                (
                    "ReadDataByIdentifier DID 0x0407",
                    Safety::ReadOnly,
                    1,
                    Some(&[0x62, 0x04, 0x07, 0x12, 0x34][..])
                ),
                (
                    "ReadDataByIdentifier DID 0xBEEF",
                    Safety::ReadOnly,
                    1,
                    Some(&[0x7F, 0x22, 0x31][..])
                ),
                ("TesterPresent", Safety::ReadOnly, 0, None),
            ]
        );
        assert!(transcript.unsolicited.is_empty());
        assert!(transcript.notices.is_empty());
        let negatives: Vec<Option<&str>> = transcript
            .exchanges
            .iter()
            .map(|exchange| exchange.negative.as_deref())
            .collect();
        assert_eq!(
            negatives,
            [None, None, None, Some("requestOutOfRange (0x31)"), None]
        );
    }

    #[test]
    fn a_source_gives_each_bus_its_own_conversations() {
        let mut source = crate::source::MemorySource::default();
        for frame in with_periodic_traffic(bench_conversation()) {
            source.push_at("can", 2, frame.id, frame.extended, frame.at_us, frame.data);
        }
        source.push_at("modbus", 2, TESTER, false, START_US, vec![0x10, 0x14]);
        source.push_at(
            "can",
            0,
            0x132,
            false,
            START_US,
            vec![0x10, 0x14, 0, 0, 0, 0, 0, 0],
        );
        let traffic = read(&source);
        let conversation = only_conversation(&traffic);
        assert_eq!(
            (
                conversation.bus,
                conversation.parties.tester,
                conversation.parties.ecu
            ),
            (2, endpoint(TESTER), endpoint(ECU))
        );
        assert_eq!(conversation.transcript.exchanges.len(), 5);
    }

    #[test]
    fn a_conversation_of_single_frames_alone_is_found() {
        let mut ecu = Ecu::new().with_did(0x0407, Did::readable([0x12, 0x34]));
        let responder = Responder::new(Framing::default(), move |request: &[u8]| {
            ecu.answer(request)
        });
        let mut talk = Talk::new(TESTER, ECU, false, START_US, responder);
        talk.exchange(&[0x3E, 0x00]);
        talk.exchange(&[0x22, 0x04, 0x07]);
        let traffic = traffic_on(0, with_periodic_traffic(talk.into_frames()));
        let conversation = only_conversation(&traffic);
        assert_eq!(conversation.parties.tester, endpoint(TESTER));
        assert_eq!(conversation.transcript.exchanges.len(), 2);
    }

    fn golden_scene() -> Vec<TimedFrame> {
        let mut ecu = Ecu::new().with_did(0x0100, Did::readable([0x0F, 0xA0]));
        let responder = Responder::new(Framing::default(), move |request: &[u8]| {
            ecu.answer(request)
        });
        let mut lone = Talk::new(0x7E1, 0x7E9, false, START_US + 400_000, responder);
        lone.exchange(&[0x22, 0x01, 0x00]);
        let mut frames = with_periodic_traffic(bench_conversation());
        frames.extend(lone.into_frames());
        frames
    }

    #[test]
    fn without_a_catalogue_the_answer_is_as_before_catalogues() {
        let golden: serde_json::Value = serde_json::from_str(include_str!(
            "../tests/fixtures/analysis/uds-traffic-golden.json"
        ))
        .unwrap();
        let traffic = traffic_on(0, golden_scene());
        assert_eq!(serde_json::to_value(&traffic).unwrap(), golden);
    }

    const PACK: &str =
        include_str!("../../../frontend/wiretap-ui/src/tests/fixtures/catalog/uds-pack.toml");

    fn pack() -> Catalogue {
        assert_eq!(wslib_wiretap_catalogue::validate::validate(PACK), []);
        Catalogue::parse(PACK).unwrap()
    }

    fn pack_ecu() -> Ecu {
        Ecu::new()
            .with_did(0xF190, Did::readable(VIN.to_vec()))
            .with_did(0x0100, Did::readable([0x0F, 0xA0]))
            .with_did(0x0407, Did::readable([0x0C, 0xE4]))
            .with_session(0x03)
            .with_dtc(wslib_uds::Dtc::new(0x01_23_45).unwrap(), 0x09)
    }

    fn talk(tester: u32, ecu: u32, at_us: u64, requests: &[&[u8]]) -> Vec<TimedFrame> {
        let mut ecu_state = pack_ecu();
        let responder = Responder::new(Framing::default(), move |request: &[u8]| {
            ecu_state.answer(request)
        });
        let mut talk = Talk::new(tester, ecu, false, at_us, responder);
        for request in requests {
            talk.exchange(request);
        }
        talk.into_frames()
    }

    fn catalogued(exchange: &Exchange) -> &Catalogued {
        exchange.catalogued.as_ref().expect("read with a catalogue")
    }

    fn values(exchange: &Exchange) -> Vec<String> {
        catalogued(exchange)
            .records
            .iter()
            .flat_map(|r| {
                r.signals
                    .iter()
                    .map(|s| format!("{}={}", s.name, s.display))
            })
            .collect()
    }

    #[test]
    fn a_declared_channel_reads_a_pair_detection_leaves_unsettled() {
        let frames = with_periodic_traffic(talk(0x7E2, 0x7EA, START_US, &[&[0x22, 0x01, 0x00]]));
        let source = source_of(0, frames);
        let detected = read_with(&source, None);
        assert_eq!(detected.conversations, []);
        assert!(!detected.unsettled.is_empty());

        let traffic = read_with(&source, Some(&pack()));
        let conversation = only_conversation(&traffic);
        assert_eq!(
            conversation.channel,
            Some(UdsChannel {
                key: "0x7E2".into(),
                node: Some("PCS".into()),
                detected: false
            })
        );
        let parties = &conversation.parties;
        assert_eq!(
            (
                parties.tester,
                parties.ecu,
                parties.exchanges,
                parties.negative
            ),
            (endpoint(0x7E2), endpoint(0x7EA), 1, 0)
        );
        let [exchange] = &conversation.transcript.exchanges[..] else {
            panic!("one exchange, got {conversation:?}");
        };
        assert_eq!(values(exchange), ["PackVoltage=400"]);
    }

    #[test]
    fn a_detected_pair_on_a_declared_channel_is_named_and_decoded() {
        let frames = with_periodic_traffic(talk(
            TESTER,
            ECU,
            START_US,
            &[
                &[0x3E, 0x00],
                &[0x22, 0xF1, 0x90],
                &[0x22, 0x01, 0x00, 0x04, 0x07],
                &[0x19, 0x02, 0xFF],
            ],
        ));
        let traffic = read_with(&source_of(0, frames), Some(&pack()));
        let conversation = only_conversation(&traffic);
        assert_eq!(
            conversation
                .channel
                .as_ref()
                .map(|c| (c.node.as_deref(), c.detected)),
            Some((Some("BMS"), true))
        );
        let exchanges = &conversation.transcript.exchanges;
        let told: Vec<(Option<&str>, Vec<String>)> = exchanges
            .iter()
            .map(|e| (catalogued(e).frame.as_deref(), values(e)))
            .collect();
        assert_eq!(
            told,
            [
                (None, vec![]),
                (
                    Some("vin"),
                    vec![format!("VIN={}", std::str::from_utf8(VIN).unwrap())]
                ),
                (
                    Some("pack_voltage"),
                    vec!["PackVoltage=400".into(), "CellMillivolts=3300".into()]
                ),
                (None, vec![]),
            ]
        );
        assert_eq!(
            catalogued(&exchanges[3]).dtcs,
            [NamedDtc {
                dtc: 0x01_23_45,
                name: "Cell over-temperature".into()
            }]
        );
    }

    #[test]
    fn a_nodes_own_names_win_and_the_files_fill_in() {
        let mut frames = talk(
            TESTER,
            ECU,
            START_US,
            &[&[0x10, 0x03], &[0x22, 0xBE, 0xEF], &[0x10, 0x03]],
        );
        frames.extend(talk(
            0x7E2,
            0x7EA,
            START_US + 500_000,
            &[&[0x10, 0x03], &[0x10, 0x03]],
        ));
        let traffic = read_with(&source_of(0, frames), Some(&pack()));
        let names: Vec<(Option<&str>, Option<&str>, Option<&str>)> = traffic
            .conversations
            .iter()
            .flat_map(|c| &c.transcript.exchanges)
            .map(|e| {
                let c = catalogued(e);
                (
                    c.session.as_deref(),
                    c.refusal.as_deref(),
                    e.negative.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            names,
            [
                (Some("BMS extended"), None, None),
                (
                    None,
                    Some("No such DID here"),
                    Some("requestOutOfRange (0x31)")
                ),
                (Some("BMS extended"), None, None),
                (Some("Extended"), None, None),
                (Some("Extended"), None, None),
            ]
        );
    }

    #[test]
    fn a_declared_safety_is_reported_apart_from_the_librarys_class() {
        let frames = talk(
            TESTER,
            ECU,
            START_US,
            &[&[0x3E, 0x00], &[0xBA, 0x01], &[0x3E, 0x00]],
        );
        let traffic = read_with(&source_of(0, frames), Some(&pack()));
        let vendor = &only_conversation(&traffic).transcript.exchanges[1];
        assert_eq!(vendor.safety, Safety::Destructive);
        let catalogued = catalogued(vendor);
        assert_eq!(catalogued.service.as_deref(), Some("Vendor log read"));
        assert_eq!(
            catalogued.declared_safety.map(|d| d.class()),
            Some(Safety::ReadOnly)
        );
        let json = serde_json::to_value(vendor).unwrap();
        assert_eq!(
            (&json["safety"], &json["catalogued"]["declaredSafety"]),
            (
                &serde_json::json!("destructive"),
                &serde_json::json!("readOnly")
            )
        );
    }

    #[test]
    fn a_transcript_serialises_for_the_frontend() {
        let traffic = traffic_on(0, bench_conversation());
        let json = serde_json::to_value(&traffic).unwrap();
        let conversation = &json["conversations"][0];
        assert_eq!(conversation["parties"]["tester"]["id"], TESTER);
        let exchange = &conversation["transcript"]["exchanges"][0];
        assert_eq!(exchange["safety"], "readOnly");
        assert_eq!(exchange["transaction"]["outcome"]["kind"], "answered");
    }
}
