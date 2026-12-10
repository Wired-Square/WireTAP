//! A decoded signal as the decoded stream, the UDS transcript and the MCP serve it.

use serde::Serialize;
use wslib_wiretap_catalogue::decode::Decoded;

// Fields are in key order: the decoded stream's bytes match what `json!` wrote.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DecodedSignalValue {
    pub display: String,
    #[cfg_attr(feature = "ts", ts(as = "Option<String>"))]
    pub format: Option<wslib_wiretap_catalogue::SignalFormat>,
    /// On a mirror frame, whether the bytes this signal covers differed from the source.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub mirror_mismatch: Option<bool>,
    pub mux_value: Option<i64>,
    pub name: String,
    /// Null when the scaled value is out of range.
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub scaled: f64,
    pub unit: Option<String>,
    pub value: f64,
}

impl From<Decoded> for DecodedSignalValue {
    fn from(s: Decoded) -> Self {
        Self {
            display: s.display,
            format: s.format,
            mirror_mismatch: None,
            mux_value: s.mux_value,
            name: s.name,
            scaled: s.scaled,
            unit: s.unit,
            value: s.value,
        }
    }
}
