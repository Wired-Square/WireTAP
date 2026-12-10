// crates/wiretap-app/src/report/mod.rs
//
// The export reports, worded by a `ReportLocale`: each report builds one `Doc`,
// written as plain text, Markdown, or an HTML body the frontend wraps in its
// theme. The structure is the lib's (`CatalogueSummary`, `changes_counts`,
// `order_totals`).

pub mod catalog;
pub mod changes;
pub mod held;
#[cfg(test)]
mod goldens;
mod locale;
mod notes;
pub mod order;

pub use locale::ReportLocale;

use serde::Deserialize;
use wiretap_analysis::FrameKey;
use wslib_wiretap_protocol::format_frame_id;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReportFormat {
    Text,
    Markdown,
    Html,
}

pub struct Doc {
    title: String,
    blocks: Vec<Block>,
    footer: String,
}

pub enum Block {
    Section(String, Vec<Block>),
    Fields(Vec<(String, String)>),
    Table(Vec<String>, Vec<Vec<Cell>>),
    List(Vec<String>),
}

pub enum Cell {
    Plain(String),
    Code(String),
    /// Text the HTML marks with a badge class.
    Tag(String, String),
}

impl Block {
    fn is_empty(&self) -> bool {
        match self {
            Block::Section(..) => false,
            Block::Fields(f) => f.is_empty(),
            Block::Table(_, rows) => rows.is_empty(),
            Block::List(items) => items.is_empty(),
        }
    }
}

impl Cell {
    fn text(&self) -> &str {
        match self {
            Cell::Plain(s) | Cell::Code(s) | Cell::Tag(s, _) => s,
        }
    }
}

impl From<String> for Cell {
    fn from(s: String) -> Self {
        Cell::Plain(s)
    }
}

impl From<&str> for Cell {
    fn from(s: &str) -> Self {
        Cell::Plain(s.into())
    }
}

const WIDTH: usize = 80;

impl Doc {
    fn new(l: &ReportLocale, title: String, blocks: Vec<Block>) -> Self {
        Self { title, blocks, footer: l.label("reports:footer") }
    }

    pub fn render(&self, format: ReportFormat) -> String {
        let mut out = String::new();
        match format {
            ReportFormat::Text => {
                let rule = "═".repeat(WIDTH);
                out += &format!("{rule}\n  {}\n{rule}\n", self.title.to_uppercase());
                text_blocks(&mut out, &self.blocks, 1);
                out += &format!("\n{rule}\n  {}\n{rule}\n", self.footer);
            }
            ReportFormat::Markdown => {
                out += &format!("# {}\n", self.title);
                markdown_blocks(&mut out, &self.blocks, 2);
                out += &format!("\n---\n\n*{}*\n", self.footer);
            }
            ReportFormat::Html => {
                out += &format!("<h1>{}</h1>\n", escape(&self.title));
                html_blocks(&mut out, &self.blocks, 2);
            }
        }
        out
    }
}

fn text_blocks(out: &mut String, blocks: &[Block], depth: usize) {
    let indent = "  ".repeat(depth.saturating_sub(1).max(1));
    for block in blocks.iter().filter(|b| !b.is_empty()) {
        out.push('\n');
        match block {
            Block::Section(title, inner) => {
                match depth {
                    1 => *out += &format!("{}\n{}\n", title.to_uppercase(), "─".repeat(WIDTH)),
                    2 => {
                        let head = format!("── {title} ");
                        let fill = WIDTH.saturating_sub(head.chars().count());
                        *out += &format!("{head}{}\n", "─".repeat(fill));
                    }
                    _ => *out += &format!("{indent}{title}\n"),
                }
                text_blocks(out, inner, depth + 1);
            }
            Block::Fields(fields) => {
                let width = fields.iter().map(|(l, _)| l.chars().count()).max().unwrap_or(0) + 1;
                for (label, value) in fields {
                    *out += &format!("{indent}{:width$} {value}\n", format!("{label}:"));
                }
            }
            Block::Table(header, rows) => {
                let widths: Vec<usize> = (0..header.len())
                    .map(|c| {
                        rows.iter()
                            .map(|r| r[c].text().chars().count())
                            .chain([header[c].chars().count()])
                            .max()
                            .unwrap_or(0)
                    })
                    .collect();
                let line = |cells: Vec<&str>| {
                    let padded: Vec<String> =
                        cells.iter().zip(&widths).map(|(c, w)| format!("{c:w$}")).collect();
                    format!("{indent}{}\n", padded.join("  ").trim_end())
                };
                *out += &line(header.iter().map(String::as_str).collect());
                let total = widths.iter().sum::<usize>() + 2 * widths.len().saturating_sub(1);
                *out += &format!("{indent}{}\n", "-".repeat(total));
                for row in rows {
                    *out += &line(row.iter().map(Cell::text).collect());
                }
            }
            Block::List(items) => {
                for item in items {
                    *out += &format!("{indent}- {item}\n");
                }
            }
        }
    }
}

fn markdown_blocks(out: &mut String, blocks: &[Block], level: usize) {
    for block in blocks.iter().filter(|b| !b.is_empty()) {
        out.push('\n');
        match block {
            Block::Section(title, inner) => {
                *out += &format!("{} {title}\n", "#".repeat(level.min(6)));
                markdown_blocks(out, inner, level + 1);
            }
            Block::Fields(fields) => {
                for (label, value) in fields {
                    *out += &format!("- **{label}:** {value}\n");
                }
            }
            Block::Table(header, rows) => {
                *out += &format!("| {} |\n", header.join(" | "));
                *out += &format!("|{}\n", "---|".repeat(header.len()));
                for row in rows {
                    let cells: Vec<String> = row
                        .iter()
                        .map(|c| match c {
                            Cell::Code(s) if !s.is_empty() => format!("`{s}`"),
                            c => c.text().replace('|', "\\|"),
                        })
                        .collect();
                    *out += &format!("| {} |\n", cells.join(" | "));
                }
            }
            Block::List(items) => {
                for item in items {
                    *out += &format!("- {item}\n");
                }
            }
        }
    }
}

fn html_blocks(out: &mut String, blocks: &[Block], level: usize) {
    for block in blocks.iter().filter(|b| !b.is_empty()) {
        match block {
            Block::Section(title, inner) => {
                let h = level.min(6);
                *out += &format!("<section class=\"level-{h}\">\n<h{h}>{}</h{h}>\n", escape(title));
                html_blocks(out, inner, level + 1);
                *out += "</section>\n";
            }
            Block::Fields(fields) => {
                *out += "<table class=\"fields\">\n";
                for (label, value) in fields {
                    *out += &format!("<tr><th>{}</th><td>{}</td></tr>\n", escape(label), escape(value));
                }
                *out += "</table>\n";
            }
            Block::Table(header, rows) => {
                let head: String = header.iter().map(|h| format!("<th>{}</th>", escape(h))).collect();
                *out += &format!("<table>\n<thead><tr>{head}</tr></thead>\n<tbody>\n");
                for row in rows {
                    let cells: String = row
                        .iter()
                        .map(|c| match c {
                            Cell::Plain(s) => format!("<td>{}</td>", escape(s)),
                            Cell::Code(s) => format!("<td><code>{}</code></td>", escape(s)),
                            Cell::Tag(s, class) => {
                                format!("<td><span class=\"badge {class}\">{}</span></td>", escape(s))
                            }
                        })
                        .collect();
                    *out += &format!("<tr>{cells}</tr>\n");
                }
                *out += "</tbody>\n</table>\n";
            }
            Block::List(items) => {
                let items: String = items.iter().map(|i| format!("<li>{}</li>", escape(i))).collect();
                *out += &format!("<ul>{items}</ul>\n");
            }
        }
    }
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// A frame as its protocol names it: a CAN id in hex, a Modbus register in
/// decimal, an RTU message as unit/function, a serial id as its one or two bytes.
pub fn frame_label(protocol: &str, key: FrameKey) -> String {
    let id = key.frame_id;
    match protocol {
        "modbus" => id.to_string(),
        "modbus_rtu" => format!("{}/0x{:02X}", id >> 8 & 0xFF, id & 0xFF),
        "serial" if id <= 0xFF => format!("0x{id:02X}"),
        "serial" => format!("0x{id:04X}"),
        _ => format_frame_id(id, key.is_extended),
    }
}

/// Bytes as hex pairs separated by spaces: `22 F1 90`.
pub(crate) fn spaced_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ")
}

/// Protocols in the order the reports list them.
pub fn protocol_rank(protocol: &str) -> u8 {
    match protocol {
        "can" | "canfd" => 0,
        "modbus" | "modbus_rtu" => 1,
        "serial" => 2,
        _ => 3,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_protocol_labels_its_frames_its_own_way() {
        let key = |id, ext| FrameKey::new(id, ext);
        assert_eq!(frame_label("can", key(0x10, false)), "0x010");
        assert_eq!(frame_label("can", key(0x10, true)), "0x00000010");
        assert_eq!(frame_label("serial", key(0x10, false)), "0x10");
        assert_eq!(frame_label("serial", key(0x1234, false)), "0x1234");
        assert_eq!(frame_label("modbus", key(40001, false)), "40001");
        assert_eq!(frame_label("modbus_rtu", key(0x0103, false)), "1/0x03");
    }

    #[test]
    fn markdown_escapes_pipes_and_html_escapes_markup() {
        let blocks = vec![Block::Table(vec!["a".into()], vec![vec![Cell::Plain("x|<y>".into())]])];
        let doc = Doc::new(&ReportLocale::default(), "T".into(), blocks);
        assert!(doc.render(ReportFormat::Markdown).contains("| x\\|<y> |"));
        assert!(doc.render(ReportFormat::Html).contains("<td>x|&lt;y&gt;</td>"));
    }
}
