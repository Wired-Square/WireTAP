//! What a catalogue says of UDS: the tunnels it declares to carry it, the
//! names in its `[node.<name>.uds]` and `[meta.uds]` tables, and the values
//! its `[frame.uds.<key>]` frames decode.

use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use serde::Serialize;
use wslib_uds::{answers, sid, Answer, DtcResponse, Nrc, Response};
use wslib_wiretap_catalogue::decode::{decode_frame, FrameDecode};
use wslib_wiretap_catalogue::{
    Catalogue, DeclaredSafety, Frame, IsoTpChannel, IsoTpTunnelPayload, UdsEntry, UdsSide,
};

use crate::decoded::DecodedSignalValue;

/// The ISO-TP tunnels `catalog` declares to carry UDS; a raw tunnel is left out.
pub fn uds_channels(catalog: &Catalogue) -> Vec<IsoTpChannel> {
    catalog
        .isotp_channels()
        .into_iter()
        .filter(|c| c.carries == IsoTpTunnelPayload::Uds)
        .collect()
}

/// The channel a tester sends requests to an ECU on.
pub fn channel_between(
    channels: &[IsoTpChannel],
    tester: u32,
    ecu: u32,
    extended: bool,
) -> Option<&IsoTpChannel> {
    channels
        .iter()
        .find(|c| (c.request_id, c.peer_id, c.extended) == (tester, ecu, extended))
}

/// One message decoded through a `[frame.uds.<key>]`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DecodedUdsRecord {
    /// The `[frame.uds.<key>]` it decoded through.
    pub frame: String,
    pub name: Option<String>,
    /// Which message of the exchange carried it.
    pub side: UdsSide,
    pub signals: Vec<DecodedSignalValue>,
}

/// A read of several DIDs splits into a record per DID; any other message is
/// one frame's, when the catalogue names it and it carries data.
pub fn decode_records(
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

/// What a catalogue names and decodes in one request and its answer.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(rename = "UdsCatalogued"))]
#[serde(rename_all = "camelCase")]
pub struct Catalogued {
    /// The `[frame.uds.<key>]` that names the request.
    pub frame: Option<String>,
    pub frame_name: Option<String>,
    /// A vendor service's name.
    pub service: Option<String>,
    /// What the catalogue declares for a vendor service: shown, never what a
    /// send or a scan acts on, which is the exchange's own `safety`.
    pub declared_safety: Option<DeclaredSafety>,
    pub session: Option<String>,
    pub security_level: Option<String>,
    /// The catalogue's name for a refusal's code.
    pub refusal: Option<String>,
    /// The DTCs in the answer that the catalogue names.
    pub dtcs: Vec<NamedDtc>,
    /// What the request and its answer decoded to, request first.
    pub records: Vec<DecodedUdsRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(rename = "UdsNamedDtc"))]
#[serde(rename_all = "camelCase")]
pub struct NamedDtc {
    pub dtc: u32,
    pub name: String,
}

impl Catalogued {
    /// `request`, and `response` when it was answered, as `node`'s catalogue reads them.
    pub fn of(
        catalog: &Catalogue,
        node: Option<&str>,
        request: &[u8],
        response: Option<&[u8]>,
    ) -> Self {
        let named = |entry: Option<&UdsEntry>| entry.and_then(|e| e.name.clone());
        let frame = catalog.uds_request_frame(node, request);
        let sub_function = |of: u8| match request {
            [service, sub, ..] if *service == of => Some(sub & 0x7F),
            _ => None,
        };
        let refusal = response
            .and_then(|r| refusal_code(request, r))
            .and_then(|code| named(catalog.uds_nrc(node, code)));
        let mut records = decode_records(catalog, node, UdsSide::Request, request);
        if let Some(response) = response {
            records.extend(decode_records(catalog, node, UdsSide::Response, response));
        }
        Self {
            frame: frame.map(|f| f.key.clone()),
            frame_name: frame.and_then(|f| f.name.clone()),
            service: request
                .first()
                .and_then(|&service| catalog.uds_service(node, service))
                .and_then(|s| s.name.clone()),
            declared_safety: catalog.uds_safety(node, request).declared,
            session: sub_function(sid::DIAGNOSTIC_SESSION_CONTROL)
                .and_then(|session| named(catalog.uds_session(node, session))),
            security_level: sub_function(sid::SECURITY_ACCESS)
                .and_then(|level| named(catalog.uds_security_level(node, level))),
            refusal,
            dtcs: response
                .map(|r| named_dtcs(catalog, node, r))
                .unwrap_or_default(),
            records,
        }
    }
}

fn named_dtcs(catalog: &Catalogue, node: Option<&str>, response: &[u8]) -> Vec<NamedDtc> {
    let Ok(Response::ReadDtcInformation {
        report: DtcResponse::ByStatusMask { dtcs, .. } | DtcResponse::SupportedDtcs { dtcs, .. },
    }) = Response::decode(response)
    else {
        return Vec::new();
    };
    dtcs.iter()
        .filter_map(|status| {
            let name = catalog.uds_dtc(node, status.dtc)?.name.clone()?;
            Some(NamedDtc {
                dtc: status.dtc.value(),
                name,
            })
        })
        .collect()
}

/// The name of each DID in `dids` that `node`'s catalogue declares a read frame for.
pub fn did_names(
    catalog: &Catalogue,
    node: Option<&str>,
    dids: RangeInclusive<u16>,
) -> BTreeMap<u16, String> {
    catalog
        .uds_frames()
        .filter_map(|f| match f.uds_request.as_deref() {
            Some(&[sid::READ_DATA_BY_IDENTIFIER, hi, lo]) => Some(u16::from_be_bytes([hi, lo])),
            _ => None,
        })
        .filter(|did| dids.contains(did))
        .filter_map(|did| {
            let [hi, lo] = did.to_be_bytes();
            let frame = catalog.uds_request_frame(node, &[sid::READ_DATA_BY_IDENTIFIER, hi, lo])?;
            Some((did, frame.name.clone()?))
        })
        .collect()
}

/// A refusal's code, when `response` refuses `request`.
pub(super) fn refusal_code(request: &[u8], response: &[u8]) -> Option<Nrc> {
    match answers(request, response)? {
        Answer::Negative { code } => Some(code),
        Answer::Positive => None,
    }
}
