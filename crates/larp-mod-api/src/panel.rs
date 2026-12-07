//! Panels of text a mod shows on the screen ([`crate::Mod::show_panel`]).
//!
//! A panel is rows of text on a grid of character cells, drawn opaque by
//! larp over the picture at the scale the system sets for text (the font is
//! ASCII). Build one with [`Panel::new`] and its row methods.

use std::ffi::CString;

use crate::{RawRow, RawSpan};

/// Where a panel shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Surface {
    /// The left side, a fifth of the way down.
    Menu = 0,
    /// The top right corner.
    Hud = 1,
}

/// A span's colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Text,
    Heading,
    Dim,
    /// A value (light blue).
    Value,
    /// Good, on (green).
    Good,
    /// Caution (amber).
    Warn,
    /// Orange.
    Accent,
    Rgb(u8, u8, u8),
}

impl Tone {
    pub const RED: Tone = Tone::Rgb(236, 96, 96);

    fn raw(self) -> (u8, [u8; 3]) {
        match self {
            Tone::Text => (0, [0; 3]),
            Tone::Heading => (1, [0; 3]),
            Tone::Dim => (2, [0; 3]),
            Tone::Value => (3, [0; 3]),
            Tone::Good => (4, [0; 3]),
            Tone::Warn => (5, [0; 3]),
            Tone::Accent => (6, [0; 3]),
            Tone::Rgb(r, g, b) => (7, [r, g, b]),
        }
    }
}

/// What a row is, which sets its height and background.
#[derive(Clone, Debug, PartialEq)]
pub enum Band {
    Plain,
    /// The panel's title row (a band of its own colour).
    Title,
    /// A highlighted row (a menu's cursor).
    Selected,
    /// A thin row with a line across.
    Rule,
    /// Twice-size text in its first span.
    Head,
    /// A bar `thick` pixels high, `fill` (0 to 1) of the way across.
    Meter { fill: f32, colour: (u8, u8, u8), thick: u8 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub column: u16,
    pub text: String,
    pub tone: Tone,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub band: Band,
    pub spans: Vec<Span>,
}

/// A panel: rows on a grid `columns` characters wide; text past the edge
/// is cut.
#[derive(Clone, Debug, PartialEq)]
pub struct Panel {
    pub columns: u16,
    pub rows: Vec<Row>,
}

impl Panel {
    pub fn new(columns: u16) -> Self {
        Panel { columns, rows: Vec::new() }
    }

    /// Adds a row of `band` with `spans` ((column, text, tone)).
    pub fn row(&mut self, band: Band, spans: impl IntoIterator<Item = (u16, String, Tone)>) -> &mut Self {
        let spans = spans.into_iter().map(|(column, text, tone)| Span { column, text, tone }).collect();
        self.rows.push(Row { band, spans });
        self
    }

    pub fn title(&mut self, text: impl Into<String>) -> &mut Self {
        self.row(Band::Title, [(0, text.into(), Tone::Heading)])
    }

    pub fn text(&mut self, text: impl Into<String>, tone: Tone) -> &mut Self {
        self.row(Band::Plain, [(0, text.into(), tone)])
    }

    /// A label on the left and its value against the right edge.
    pub fn pair(&mut self, label: impl Into<String>, value: impl Into<String>, tone: Tone) -> &mut Self {
        let value = value.into();
        let at = self.columns.saturating_sub(value.chars().count() as u16);
        self.row(Band::Plain, [(0, label.into(), Tone::Text), (at, value, tone)])
    }

    pub fn rule(&mut self) -> &mut Self {
        self.row(Band::Rule, [])
    }

    /// A label row and a bar under it, `fill` of the way across.
    pub fn meter(&mut self, label: impl Into<String>, fill: f32, colour: (u8, u8, u8)) -> &mut Self {
        let pct = format!("{:.0}%", (fill.clamp(0.0, 1.0) * 100.0));
        self.pair(label, pct, Tone::Value);
        self.row(Band::Meter { fill: fill.clamp(0.0, 1.0), colour, thick: 6 }, [])
    }

    /// The panel as the ABI has it, for the length of `f`.
    pub(crate) fn with_raw<R>(&self, f: impl FnOnce(u16, &[RawRow]) -> R) -> R {
        let texts: Vec<Vec<CString>> = self
            .rows
            .iter()
            .map(|r| r.spans.iter().map(|s| CString::new(s.text.replace('\0', "")).unwrap_or_default()).collect())
            .collect();
        let spans: Vec<Vec<RawSpan>> = self
            .rows
            .iter()
            .zip(&texts)
            .map(|(r, texts)| {
                r.spans
                    .iter()
                    .zip(texts)
                    .map(|(s, t)| {
                        let (tone, rgb) = s.tone.raw();
                        RawSpan { text: t.as_ptr(), column: s.column, tone, rgb }
                    })
                    .collect()
            })
            .collect();
        let rows: Vec<RawRow> = self
            .rows
            .iter()
            .zip(&spans)
            .map(|(r, spans)| {
                let (band, rgb, value, thick) = match r.band {
                    Band::Plain => (0, [0; 3], 0, 0),
                    Band::Title => (1, [0; 3], 0, 0),
                    Band::Selected => (2, [0; 3], 0, 0),
                    Band::Rule => (3, [0; 3], 0, 0),
                    Band::Head => (4, [0; 3], 0, 0),
                    Band::Meter { fill, colour: (r, g, b), thick } => (5, [r, g, b], (fill.clamp(0.0, 1.0) * 65535.0) as u16, thick),
                };
                RawRow { spans: spans.as_ptr(), span_count: spans.len() as u32, band, rgb, value, thick, reserved: 0 }
            })
            .collect();
        f(self.columns, &rows)
    }
}
