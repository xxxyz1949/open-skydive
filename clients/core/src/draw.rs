//! Drawing on the client's overlay: the draw line grammar (`x-draw` in
//! `protocol/openskydive-protocol.v1.json`), placement in global points, and
//! the board of drawings on screen. Mirrors the macOS `Draw.swift` /
//! `DrawGeometry.swift` and Python `openskydive.draw`.
//!
//! Drawing never posts input: every draw line is acknowledged with
//! `observed.via = "overlay"` in every mode, Guide included.

use serde::{Deserialize, Serialize};

use crate::lines;
use crate::plan::Mapping;

pub const MAX_LABEL: usize = 120;
pub const MAX_TEXT: usize = 120;
pub const MAX_CARD: usize = 600;
pub const MAX_ANSWER: usize = 4000;
pub const MAX_STROKE_POINTS: usize = 48;
pub const MAX_INK_MOVES: usize = 64;
pub const MAX_STEP: i64 = 99;
pub const MAX_WIDTH: i64 = 24;
pub const MIN_SPEED: i64 = 50;
pub const MAX_SPEED: i64 = 4000;
/// Drawings on screen at once (the oldest one not kept goes first) and kept ones.
pub const MAX_ON_SCREEN: usize = 24;
pub const MAX_KEPT: usize = 8;
/// Seconds a drawing stays before it fades (unless kept or an answer card).
pub const LIFE_S: f64 = 6.0;
pub const FADE_S: f64 = 0.8;

pub const COLORS: [&str; 15] = [
    "red", "orange", "yellow", "green", "mint", "teal", "cyan", "blue", "indigo", "purple", "pink", "brown", "gray",
    "white", "black",
];
pub const REFUSED_ICONS: [&str; 2] = ["apple.logo", "applelogo"];
pub const MIN_ALPHA: u8 = 0x40;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DrawShape {
    Box,
    Highlight,
    Circle,
    Ellipse,
    Line,
    Arrow,
    Stroke,
    Step,
    Label,
    Card,
    Text,
    Pen,
    Marker,
    Erase,
    Answer,
    Clear,
}

impl DrawShape {
    pub fn from_verb(verb: &str) -> Option<DrawShape> {
        Some(match verb.to_ascii_lowercase().as_str() {
            "box" | "rect" | "rectangle" => DrawShape::Box,
            "highlight" => DrawShape::Highlight,
            "circle" => DrawShape::Circle,
            "ellipse" | "oval" => DrawShape::Ellipse,
            "line" => DrawShape::Line,
            "arrow" => DrawShape::Arrow,
            "stroke" | "polyline" => DrawShape::Stroke,
            "step" | "badge" => DrawShape::Step,
            "label" => DrawShape::Label,
            "card" | "callout" => DrawShape::Card,
            "text" => DrawShape::Text,
            "pen" => DrawShape::Pen,
            "marker" | "highlighter" => DrawShape::Marker,
            "erase" | "eraser" => DrawShape::Erase,
            "answer" => DrawShape::Answer,
            "clear" => DrawShape::Clear,
            _ => return None,
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            DrawShape::Box => "box",
            DrawShape::Highlight => "highlight",
            DrawShape::Circle => "circle",
            DrawShape::Ellipse => "ellipse",
            DrawShape::Line => "line",
            DrawShape::Arrow => "arrow",
            DrawShape::Stroke => "stroke",
            DrawShape::Step => "step",
            DrawShape::Label => "label",
            DrawShape::Card => "card",
            DrawShape::Text => "text",
            DrawShape::Pen => "pen",
            DrawShape::Marker => "marker",
            DrawShape::Erase => "erase",
            DrawShape::Answer => "answer",
            DrawShape::Clear => "clear",
        }
    }

    /// Shapes that also take `#N` (an element of the turn's table).
    pub fn takes_element(self) -> bool {
        matches!(
            self,
            DrawShape::Box
                | DrawShape::Highlight
                | DrawShape::Circle
                | DrawShape::Ellipse
                | DrawShape::Arrow
                | DrawShape::Step
                | DrawShape::Label
                | DrawShape::Card
                | DrawShape::Answer
        )
    }

    /// Shapes with an optional quoted label.
    pub fn takes_label(self) -> bool {
        matches!(
            self,
            DrawShape::Box
                | DrawShape::Highlight
                | DrawShape::Circle
                | DrawShape::Ellipse
                | DrawShape::Arrow
                | DrawShape::Step
        )
    }

    /// Shapes whose quoted text is required.
    pub fn needs_text(self) -> bool {
        matches!(self, DrawShape::Label | DrawShape::Card | DrawShape::Text | DrawShape::Answer)
    }

    pub fn takes_width(self) -> bool {
        matches!(
            self,
            DrawShape::Line
                | DrawShape::Arrow
                | DrawShape::Stroke
                | DrawShape::Pen
                | DrawShape::Marker
                | DrawShape::Box
                | DrawShape::Highlight
                | DrawShape::Circle
                | DrawShape::Ellipse
        )
    }

    pub fn takes_icon(self) -> bool {
        matches!(self, DrawShape::Label | DrawShape::Card | DrawShape::Step | DrawShape::Answer)
    }

    pub fn paced(self) -> bool {
        matches!(self, DrawShape::Stroke | DrawShape::Pen | DrawShape::Marker)
    }

    pub fn is_ink(self) -> bool {
        matches!(self, DrawShape::Pen | DrawShape::Marker)
    }
}

/// One parsed draw line (`circle 40 18 12 @c color=red keep`, `box #2 "Search"`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DrawSpec {
    pub shape: DrawShape,
    /// Frame pixels as written: box/ellipse/erase X Y W H, circle X Y R,
    /// line/arrow X1 Y1 X2 Y2, stroke X1 Y1 ..., pen/marker X Y DX DY ...,
    /// step/label/card/text/answer X Y. Empty with `element` or free `answer`.
    #[serde(default)]
    pub nums: Vec<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub element: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<i64>,
    /// Label (box, circle, arrow, step...) or text (label, card, text, answer).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default)]
    pub keep: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<i64>,
    #[serde(default)]
    pub straight: bool,
}

impl DrawSpec {
    fn bare(shape: DrawShape) -> Self {
        DrawSpec {
            shape,
            nums: Vec::new(),
            element: None,
            step: None,
            text: None,
            id: None,
            color: None,
            keep: false,
            icon: None,
            width: None,
            speed: None,
            straight: false,
        }
    }
}

fn is_number(t: &str) -> bool {
    let s = t.strip_prefix('-').unwrap_or(t);
    let (whole, frac) = match s.split_once('.') {
        Some((a, b)) => (a, Some(b)),
        None => (s, None),
    };
    !whole.is_empty()
        && whole.bytes().all(|b| b.is_ascii_digit())
        && frac.is_none_or(|f| !f.is_empty() && f.bytes().all(|b| b.is_ascii_digit()))
}

fn is_quoted(t: &str) -> bool {
    t.len() >= 2 && t.starts_with(['"', '\'']) && t.chars().next() == t.chars().last()
}

fn element_ref(t: &str) -> Option<u32> {
    let digits = t.strip_prefix('#')?;
    if digits.is_empty() || digits.len() > 6 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: u32 = digits.parse().ok()?;
    (1..=100_000).contains(&n).then_some(n)
}

fn number(t: &str) -> Option<i64> {
    if !is_number(t) {
        return None;
    }
    lines::int(Some(t)).ok()
}

/// Split on spaces and commas outside quotes (mirror of `draw.tokens`).
fn draw_tokens(rest: &str) -> Result<Vec<String>, String> {
    let chars: Vec<char> = rest.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        while i < chars.len() && (chars[i].is_whitespace() || chars[i] == ',') {
            i += 1;
        }
        if i >= chars.len() {
            break;
        }
        if chars[i] == '"' || chars[i] == '\'' {
            let q = chars[i];
            let start = i;
            i += 1;
            let mut closed = false;
            while i < chars.len() {
                if chars[i] == '\\' {
                    i += 2;
                    continue;
                }
                if chars[i] == q {
                    closed = true;
                    i += 1;
                    break;
                }
                i += 1;
            }
            if !closed {
                return Err("unterminated quoted string".into());
            }
            out.push(chars[start..i].iter().collect());
        } else {
            let start = i;
            while i < chars.len()
                && !chars[i].is_whitespace()
                && chars[i] != ','
                && chars[i] != '"'
                && chars[i] != '\''
            {
                i += 1;
            }
            out.push(chars[start..i].iter().collect());
        }
    }
    Ok(out)
}

fn draw_text(raw: &str, shape: DrawShape) -> Result<String, String> {
    let unq = lines::unquote(raw)?;
    if matches!(shape, DrawShape::Card | DrawShape::Answer) {
        let text = unq.trim().to_string();
        let limit = if shape == DrawShape::Card { MAX_CARD } else { MAX_ANSWER };
        if text.is_empty() {
            return Err(format!("{} needs text", shape.as_str()));
        }
        if text.chars().count() > limit {
            return Err(format!("{} text longer than {limit} chars", shape.as_str()));
        }
        if text.chars().any(|c| c.is_control() && c != '\n' && c != '\t') {
            return Err(format!("{} text has control characters", shape.as_str()));
        }
        Ok(text)
    } else {
        let text = unq.split_whitespace().collect::<Vec<_>>().join(" ");
        let limit = if shape == DrawShape::Text { MAX_TEXT } else { MAX_LABEL };
        if shape.needs_text() && text.is_empty() {
            return Err(format!("{} needs text", shape.as_str()));
        }
        if text.chars().count() > limit || text.chars().any(char::is_control) {
            return Err(format!(
                "{} text must be 1-{limit} printable chars on one line",
                shape.as_str()
            ));
        }
        Ok(text)
    }
}

fn valid_id(name: &str) -> bool {
    (1..=24).contains(&name.len())
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn parse_options(spec: &mut DrawSpec, opts: &[String], verb: &str) -> Result<(), String> {
    for o in opts {
        let (key_raw, eq, value) = match o.split_once('=') {
            Some((k, v)) => (k, true, v),
            None => (o.as_str(), false, ""),
        };
        let key = key_raw.to_ascii_lowercase();
        if let Some(name) = o.strip_prefix('@') {
            if !valid_id(name) {
                return Err(format!("bad id {o:?}: 1-24 letters, digits, - or _"));
            }
            spec.id = Some(name.to_string());
        } else if key == "id" && eq {
            if !valid_id(value) {
                return Err(format!("bad id {value:?}: 1-24 letters, digits, - or _"));
            }
            spec.id = Some(value.to_string());
        } else if key == "keep" && !eq {
            spec.keep = true;
        } else if key == "straight" && !eq && spec.shape == DrawShape::Arrow {
            spec.straight = true;
        } else if ((key == "color" || key == "colour") && eq) || (!eq && COLORS.contains(&key.as_str())) {
            let c = if eq { value } else { key.as_str() };
            let lower = c.to_ascii_lowercase();
            if COLORS.contains(&lower.as_str()) {
                spec.color = Some(lower);
            } else if let Some(hex) = lower.strip_prefix('#') {
                let ok = (hex.len() == 6 || hex.len() == 8) && hex.bytes().all(|b| b.is_ascii_hexdigit());
                if !ok {
                    return Err(format!(
                        "unknown color {c:?}: use a name (red, orange, yellow, green, mint, teal...) or #RRGGBB"
                    ));
                }
                if hex.len() == 8 {
                    let alpha = u8::from_str_radix(&hex[6..], 16).unwrap_or(0);
                    if alpha < MIN_ALPHA {
                        return Err(format!(
                            "color {c:?} is nearly invisible: alpha at least {MIN_ALPHA:02x}"
                        ));
                    }
                }
                spec.color = Some(lower);
            } else {
                return Err(format!(
                    "unknown color {c:?}: use a name (red, orange, yellow, green, mint, teal...) or #RRGGBB"
                ));
            }
        } else if key == "icon" && eq && spec.shape.takes_icon() {
            let ok = (1..=48).contains(&value.len())
                && value.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.');
            if !ok {
                return Err(format!("bad icon {value:?}: an SF Symbol name like star.fill"));
            }
            if REFUSED_ICONS.contains(&value) {
                return Err(format!(
                    "icon {value:?} is not allowed: a drawing never wears the system's marks"
                ));
            }
            spec.icon = Some(value.to_string());
        } else if key == "width" && eq && spec.shape.takes_width() {
            match number(value) {
                Some(w) if (1..=MAX_WIDTH).contains(&w) => spec.width = Some(w),
                _ => return Err(format!("width must be 1-{MAX_WIDTH}")),
            }
        } else if key == "speed" && eq && spec.shape.paced() {
            let s = match value.to_ascii_lowercase().as_str() {
                "slow" => Some(300),
                "normal" => Some(700),
                "fast" => Some(1600),
                _ => number(value),
            };
            match s {
                Some(s) if (MIN_SPEED..=MAX_SPEED).contains(&s) => spec.speed = Some(s),
                _ => {
                    return Err(format!(
                        "speed must be slow, normal, fast or {MIN_SPEED}-{MAX_SPEED}"
                    ));
                }
            }
        } else {
            return Err(format!("unknown {verb} option {o:?}"));
        }
    }
    Ok(())
}

fn needs(shape: DrawShape) -> &'static str {
    match shape {
        DrawShape::Box => "box needs X Y W H or #N",
        DrawShape::Highlight => "highlight needs X Y W H",
        DrawShape::Ellipse => "ellipse needs X Y W H or #N",
        DrawShape::Circle => "circle needs X Y R",
        DrawShape::Line => "line needs X1 Y1 X2 Y2",
        DrawShape::Arrow => "arrow needs X1 Y1 X2 Y2",
        DrawShape::Label => "label needs X Y \"text\" or #N \"text\"",
        DrawShape::Card => "card needs X Y \"text\" or #N \"text\"",
        DrawShape::Text => "text needs X Y \"text\"",
        DrawShape::Stroke => "stroke needs 2-48 points: X1 Y1 X2 Y2 ...",
        DrawShape::Pen => "pen needs X Y then moves DX DY",
        DrawShape::Marker => "marker needs X Y then moves DX DY",
        DrawShape::Step => "step needs K X Y or K #N",
        DrawShape::Erase => "erase needs @id or X Y W H",
        DrawShape::Answer => "answer needs \"text\" (answer \"...\", answer #N \"...\", answer X Y \"...\")",
        DrawShape::Clear => "clear takes no arguments",
    }
}

fn validate_geometry(spec: &mut DrawSpec, nums: Vec<i64>, verb: &str) -> Result<(), String> {
    let shape = spec.shape;
    let n = nums.len();
    let shape_need = |shape: DrawShape| -> Option<&'static str> {
        Some(match shape {
            DrawShape::Box | DrawShape::Highlight | DrawShape::Ellipse => needs(shape),
            DrawShape::Circle => needs(DrawShape::Circle),
            DrawShape::Line => needs(DrawShape::Line),
            DrawShape::Arrow => needs(DrawShape::Arrow),
            DrawShape::Label => needs(DrawShape::Label),
            DrawShape::Card => needs(DrawShape::Card),
            DrawShape::Text => needs(DrawShape::Text),
            _ => return None,
        })
    };
    let counts = |shape: DrawShape| -> Option<usize> {
        match shape {
            DrawShape::Box | DrawShape::Highlight | DrawShape::Ellipse | DrawShape::Line | DrawShape::Arrow => {
                Some(4)
            }
            DrawShape::Circle => Some(3),
            DrawShape::Label | DrawShape::Card | DrawShape::Text => Some(2),
            _ => None,
        }
    };
    if let Some(c) = counts(shape) {
        if n != c {
            return Err(shape_need(shape).unwrap_or("needs coordinates").into());
        }
    } else {
        match shape {
            DrawShape::Step => {
                if n != 2 {
                    return Err(needs(DrawShape::Step).into());
                }
            }
            DrawShape::Stroke => {
                if n % 2 != 0 || !(4..=2 * MAX_STROKE_POINTS).contains(&n) {
                    return Err(needs(DrawShape::Stroke).into());
                }
            }
            DrawShape::Pen | DrawShape::Marker => {
                if n % 2 != 0 || !(4..=2 + 2 * MAX_INK_MOVES).contains(&n) {
                    return Err(format!(
                        "{} needs X Y then 1-{MAX_INK_MOVES} moves DX DY",
                        shape.as_str()
                    ));
                }
            }
            DrawShape::Erase => {
                if n == 0 {
                    if spec.id.is_none()
                        || spec.color.is_some()
                        || spec.keep
                        || spec.icon.is_some()
                        || spec.width.is_some()
                        || spec.speed.is_some()
                        || spec.straight
                    {
                        return Err(needs(DrawShape::Erase).into());
                    }
                } else if n != 4
                    || spec.id.is_some()
                    || spec.color.is_some()
                    || spec.keep
                    || spec.icon.is_some()
                    || spec.width.is_some()
                    || spec.speed.is_some()
                    || spec.straight
                {
                    return Err(needs(DrawShape::Erase).into());
                }
            }
            DrawShape::Answer => {
                if n != 0 && n != 2 {
                    return Err(needs(DrawShape::Answer).into());
                }
            }
            _ => {}
        }
    }
    match shape {
        DrawShape::Box | DrawShape::Highlight | DrawShape::Ellipse
        | DrawShape::Erase if n == 4 =>
        {
            let (x, y, w, h) = (nums[0], nums[1], nums[2], nums[3]);
            if x < 0 || y < 0 {
                return Err(format!("{verb} corner {x},{y} outside screenshot"));
            }
            if w <= 0 || h <= 0 {
                return Err(format!("{verb} needs positive W H"));
            }
        }
        DrawShape::Circle => {
            if nums[0] < 0 || nums[1] < 0 {
                return Err(format!("circle centre {},{} outside screenshot", nums[0], nums[1]));
            }
            if nums[2] <= 0 {
                return Err("circle needs a positive R".into());
            }
        }
        DrawShape::Line | DrawShape::Arrow => {
            if nums[0] < 0 || nums[1] < 0 || nums[2] < 0 || nums[3] < 0 {
                return Err(format!("{verb} point outside screenshot"));
            }
            if nums[0] == nums[2] && nums[1] == nums[3] {
                return Err(format!("{verb} needs two different points"));
            }
        }
        DrawShape::Stroke => {
            if nums.chunks_exact(2).any(|p| p[0] < 0 || p[1] < 0) {
                return Err("stroke point outside screenshot".into());
            }
        }
        DrawShape::Pen | DrawShape::Marker => {
            let (mut cx, mut cy) = (nums[0], nums[1]);
            if cx < 0 || cy < 0 {
                return Err(format!("{verb} start {cx},{cy} outside screenshot"));
            }
            for m in nums[2..].chunks_exact(2) {
                cx += m[0];
                cy += m[1];
                if cx < 0 || cy < 0 {
                    return Err(format!("{verb} runs outside screenshot at {cx},{cy}"));
                }
            }
        }
        _ => {
            if n == 2 && (nums[0] < 0 || nums[1] < 0) {
                return Err(format!("{verb} {},{} outside screenshot", nums[0], nums[1]));
            }
        }
    }
    spec.nums = nums;
    Ok(())
}

/// Parse one draw line (verb already lowercased/canonicalized; aliases also work).
pub fn parse_draw(verb: &str, rest: &str) -> Result<DrawSpec, String> {
    let shape = DrawShape::from_verb(verb).ok_or_else(|| format!("unknown draw verb {verb}"))?;
    if shape == DrawShape::Clear {
        if !rest.trim().is_empty() {
            return Err("clear takes no arguments".into());
        }
        return Ok(DrawSpec::bare(shape));
    }
    let mut toks = draw_tokens(rest)?;
    if shape == DrawShape::Answer {
        if let Some(first) = toks.first_mut() {
            if let Some(stripped) = first.strip_prefix(':') {
                if stripped.is_empty() {
                    toks.remove(0);
                } else {
                    *first = stripped.to_string();
                }
            }
        }
    }
    let first = toks.first().cloned().unwrap_or_default();
    let starts = !first.is_empty()
        && (number(&first).is_some()
            || element_ref(&first).is_some()
            || is_quoted(&first)
            || (shape == DrawShape::Erase && first.starts_with('@')));
    if shape == DrawShape::Answer && !toks.is_empty() && !starts {
        // `answer The menu is at the top`: the rest is the text.
        let body = rest
            .trim()
            .strip_prefix(':')
            .unwrap_or(rest.trim())
            .trim()
            .replace('"', "\\\"");
        toks = vec![format!("\"{body}\"")];
    }
    if toks.is_empty() {
        return Err(needs(shape).into());
    }
    let mut spec = DrawSpec::bare(shape);
    let mut nums: Vec<i64> = Vec::new();
    let mut i = 0usize;
    if shape == DrawShape::Step {
        let k = number(&first).ok_or_else(|| needs(DrawShape::Step).to_string())?;
        if !(1..=MAX_STEP).contains(&k) {
            return Err(format!("step number must be 1-{MAX_STEP}"));
        }
        spec.step = Some(k);
        i = 1;
    }
    if i < toks.len() && element_ref(&toks[i]).is_some() {
        let n = element_ref(&toks[i]).unwrap();
        if !shape.takes_element() {
            return Err(format!("{verb} takes coordinates, not #N"));
        }
        spec.element = Some(n);
        i += 1;
    } else {
        while i < toks.len() {
            if let Some(v) = number(&toks[i]) {
                nums.push(v);
                i += 1;
            } else {
                break;
            }
        }
    }
    if i < toks.len() && is_quoted(&toks[i]) {
        let text = draw_text(&toks[i], shape)?;
        if !(shape.takes_label() || shape.needs_text()) {
            return Err(format!("{verb} takes no text"));
        }
        spec.text = Some(text);
        i += 1;
    }
    parse_options(&mut spec, &toks[i..], verb)?;
    if shape.needs_text() && spec.text.is_none() {
        return Err(needs(shape).into());
    }
    if spec.element.is_none() {
        validate_geometry(&mut spec, nums, verb)?;
    }
    if spec.text.as_deref() == Some("") {
        spec.text = None;
    }
    Ok(spec)
}

// ------------------------------------------------------------------ placement

/// Where a drawing lands, in global points.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DrawPlacement {
    /// Bounds of the shape, `[x, y, w, h]` in global points.
    pub rect: [f64; 4],
    /// Line/arrow ends, stroke and ink points (absolute).
    #[serde(default)]
    pub points: Vec<[f64; 2]>,
    /// Where text, badges and cards attach.
    pub anchor: [f64; 2],
}

impl DrawPlacement {
    pub fn new(rect: [f64; 4], points: Vec<[f64; 2]>, anchor: Option<[f64; 2]>) -> Self {
        let anchor = anchor.unwrap_or([rect[0] + rect[2] / 2.0, rect[1] + rect[3]]);
        DrawPlacement { rect, points, anchor }
    }
}

fn bounding(pts: &[[f64; 2]]) -> [f64; 4] {
    let Some(first) = pts.first() else {
        return [0.0, 0.0, 0.0, 0.0];
    };
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (first[0], first[1], first[0], first[1]);
    for p in &pts[1..] {
        min_x = min_x.min(p[0]);
        min_y = min_y.min(p[1]);
        max_x = max_x.max(p[0]);
        max_y = max_y.max(p[1]);
    }
    [min_x, min_y, max_x - min_x, max_y - min_y]
}

/// Where `spec` lands on the frame `mapping` describes. `bounds` is the
/// display the drawing is on, `[x, y, w, h]` in global points.
pub fn place(spec: &DrawSpec, mapping: &Mapping, bounds: [f64; 4]) -> Option<DrawPlacement> {
    let [fw, fh] = mapping.frame;
    if fw == 0 || fh == 0 {
        return None;
    }
    let sx = mapping.region[2] / fw as f64;
    let sy = mapping.region[3] / fh as f64;
    let g = |x: i64, y: i64| -> [f64; 2] {
        [
            mapping.region[0] + (x as f64 + 0.5) * sx,
            mapping.region[1] + (y as f64 + 0.5) * sy,
        ]
    };
    let len = |dx: i64, dy: i64| -> [f64; 2] { [dx as f64 * sx, dy as f64 * sy] };
    let n = &spec.nums;
    let placement = match spec.shape {
        DrawShape::Box | DrawShape::Highlight | DrawShape::Ellipse | DrawShape::Erase => {
            if n.len() != 4 {
                return None;
            }
            let a = g(n[0], n[1]);
            let sz = len(n[2], n[3]);
            // to_global maps a pixel to its centre; the box starts at its corner.
            let half = len(1, 1);
            DrawPlacement::new(
                [a[0] - half[0] / 2.0, a[1] - half[1] / 2.0, sz[0], sz[1]],
                Vec::new(),
                None,
            )
        }
        DrawShape::Circle => {
            if n.len() != 3 {
                return None;
            }
            let c = g(n[0], n[1]);
            let r = n[2] as f64 * sx;
            DrawPlacement::new([c[0] - r, c[1] - r, 2.0 * r, 2.0 * r], Vec::new(), None)
        }
        DrawShape::Line | DrawShape::Arrow => {
            if n.len() != 4 {
                return None;
            }
            let a = g(n[0], n[1]);
            let b = g(n[2], n[3]);
            DrawPlacement::new(bounding(&[a, b]), vec![a, b], Some(a))
        }
        DrawShape::Stroke => {
            if n.len() < 4 || n.len() % 2 != 0 {
                return None;
            }
            let pts: Vec<[f64; 2]> = n.chunks_exact(2).map(|c| g(c[0], c[1])).collect();
            let rect = bounding(&pts);
            DrawPlacement::new(rect, pts, None)
        }
        DrawShape::Pen | DrawShape::Marker => {
            if n.len() < 4 || n.len() % 2 != 0 {
                return None;
            }
            let (mut x, mut y) = (n[0], n[1]);
            let mut pts = vec![g(x, y)];
            for mv in n[2..].chunks_exact(2) {
                x += mv[0];
                y += mv[1];
                pts.push(g(x, y));
            }
            let rect = bounding(&pts);
            DrawPlacement::new(rect, pts, None)
        }
        DrawShape::Step | DrawShape::Label | DrawShape::Card | DrawShape::Text | DrawShape::Answer => {
            if n.len() != 2 {
                return None;
            }
            let p = g(n[0], n[1]);
            DrawPlacement::new([p[0] - 13.0, p[1] - 13.0, 26.0, 26.0], Vec::new(), Some(p))
        }
        DrawShape::Clear => return None,
    };
    let _ = bounds;
    Some(placement)
}

/// An `answer` card with no coordinates or element: top-right of the display.
pub fn free_answer_place(bounds: [f64; 4]) -> DrawPlacement {
    let (x0, y0, bw, bh) = if bounds[2] > 0.0 && bounds[3] > 0.0 {
        (bounds[0], bounds[1], bounds[2], bounds[3])
    } else {
        (0.0, 0.0, 1280.0, 800.0)
    };
    let w = (bw - 48.0).clamp(280.0, 520.0);
    let h = (260.0_f64.min(bh - 96.0)).max(80.0);
    let rect = [x0 + bw - w - 24.0, y0 + 48.0, w, h];
    DrawPlacement::new(rect, Vec::new(), Some([rect[0], rect[1]]))
}

/// An arrow that comes in from outside `el` and stops just short of its edge.
pub fn arrow_to_element(el: [f64; 4], bounds: [f64; 4], reach: f64) -> ([f64; 2], [f64; 2]) {
    let [x, y, w, h] = el;
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    let inside_bounds = |p: [f64; 2]| {
        bounds[2] > 0.0
            && bounds[3] > 0.0
            && p[0] >= bounds[0] + 12.0
            && p[0] <= bounds[0] + bounds[2] - 12.0
            && p[1] >= bounds[1] + 12.0
            && p[1] <= bounds[1] + bounds[3] - 12.0
    };
    let dirs = [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)];
    let mut start = [x - reach, y - reach * 0.6];
    for (dx, dy) in dirs {
        let s = [
            (if dx < 0.0 { x } else { x + w }) + dx * reach,
            (if dy < 0.0 { y } else { y + h }) + dy * reach * 0.6,
        ];
        if bounds[2] <= 0.0 || bounds[3] <= 0.0 || inside_bounds(s) {
            start = s;
            break;
        }
    }
    let dx = start[0] - cx;
    let dy = start[1] - cy;
    let (rgw, rgh) = (w + 12.0, h + 12.0);
    let end = if dx == 0.0 && dy == 0.0 {
        [cx, cy]
    } else {
        let tx = if dx == 0.0 { f64::INFINITY } else { (rgw / 2.0) / dx.abs() };
        let ty = if dy == 0.0 { f64::INFINITY } else { (rgh / 2.0) / dy.abs() };
        let t = tx.min(ty).min(1.0);
        [cx + dx * t, cy + dy * t]
    };
    (start, end)
}

/// Where a `#N` drawing lands on an element's frame (global points).
pub fn place_on_element(spec: &DrawSpec, el: [f64; 4], bounds: [f64; 4]) -> Option<DrawPlacement> {
    let [x, y, w, h] = el;
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    let p = match spec.shape {
        DrawShape::Box | DrawShape::Highlight => return Some(DrawPlacement::new([x - 4.0, y - 4.0, w + 8.0, h + 8.0], Vec::new(), None)),
        DrawShape::Ellipse => return Some(DrawPlacement::new([x - 10.0, y - 8.0, w + 20.0, h + 16.0], Vec::new(), None)),
        DrawShape::Circle => {
            let r = (w * w + h * h).sqrt() / 2.0 + 4.0;
            return Some(DrawPlacement::new([cx - r, cy - r, 2.0 * r, 2.0 * r], Vec::new(), None));
        }
        DrawShape::Arrow => {
            let (a, b) = arrow_to_element(el, bounds, 90.0);
            return Some(DrawPlacement::new(bounding(&[a, b]), vec![a, b], Some(a)));
        }
        DrawShape::Step => [x - 4.0, cy],
        DrawShape::Label => return Some(DrawPlacement::new(el, Vec::new(), Some([cx, y + h + 6.0]))),
        DrawShape::Card | DrawShape::Answer => {
            return Some(DrawPlacement::new(el, Vec::new(), Some([x + w + 12.0, y])));
        }
        _ => return None,
    };
    Some(DrawPlacement::new([p[0] - 13.0, p[1] - 13.0, 26.0, 26.0], Vec::new(), Some(p)))
}

// ------------------------------------------------------------------ the board

#[derive(Debug, Clone, PartialEq)]
pub struct DrawItem {
    pub id: String,
    pub spec: DrawSpec,
    pub place: DrawPlacement,
    /// Session clock (seconds) when the drawing appeared.
    pub start: f64,
    /// When it starts fading; `None` stays until erased/cleared/dismissed.
    pub until: Option<f64>,
    /// Draws on an accessibility element and follows it.
    pub on_element: bool,
}

impl DrawItem {
    pub fn kept(&self) -> bool {
        self.spec.keep || self.spec.shape == DrawShape::Answer || self.until.is_none()
    }
    /// True after the fade-out finished at `now`.
    pub fn gone(&self, now: f64) -> bool {
        self.until.is_some_and(|until| now > until + FADE_S)
    }
    /// 0...1, fading out over the last `FADE_S` seconds.
    pub fn opacity(&self, now: f64) -> f64 {
        match self.until {
            None => 1.0,
            Some(until) => ((until + FADE_S - now) / FADE_S).clamp(0.0, 1.0),
        }
    }
}

#[derive(Debug, Clone)]
pub struct DrawBoard {
    items: Vec<DrawItem>,
    pub max_on_screen: usize,
    pub max_kept: usize,
    serial: u64,
}

impl Default for DrawBoard {
    fn default() -> Self {
        Self::new()
    }
}

impl DrawBoard {
    pub fn new() -> Self {
        DrawBoard {
            items: Vec::new(),
            max_on_screen: MAX_ON_SCREEN,
            max_kept: MAX_KEPT,
            serial: 0,
        }
    }

    pub fn items(&self) -> &[DrawItem] {
        &self.items
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn kept(&self) -> usize {
        self.items.iter().filter(|i| i.spec.keep).count()
    }

    /// Add (or replace the drawing with the same `@id`). Returns the ids of
    /// drawings pushed out (the oldest ones not kept).
    pub fn add(&mut self, spec: DrawSpec, place: DrawPlacement, now: f64, on_element: bool) -> Result<Vec<String>, String> {
        let make = |serial: u64, spec: &DrawSpec, place: DrawPlacement| DrawItem {
            id: spec.id.clone().unwrap_or_else(|| format!("d{serial}")),
            until: if spec.keep || spec.shape == DrawShape::Answer {
                None
            } else {
                Some(now + LIFE_S)
            },
            spec: spec.clone(),
            place,
            start: now,
            on_element,
        };
        if let Some(name) = spec.id.clone() {
            if let Some(i) = self.items.iter().position(|it| it.spec.id.as_deref() == Some(name.as_str())) {
                let was_kept = self.items[i].spec.keep;
                if spec.keep && !was_kept && self.kept() >= self.max_kept {
                    return Err(format!("draw_limit: at most {} kept drawings", self.max_kept));
                }
                self.serial += 1;
                let item = make(self.serial, &spec, place);
                self.items[i] = item;
                return Ok(Vec::new());
            }
        }
        if spec.keep && self.kept() >= self.max_kept {
            return Err(format!(
                "draw_limit: at most {} kept drawings; erase some first",
                self.max_kept
            ));
        }
        let mut evicted = Vec::new();
        while self.items.len() >= self.max_on_screen {
            if let Some(i) = self.items.iter().position(|it| !it.spec.keep) {
                evicted.push(self.items.remove(i).id);
            } else {
                return Err(format!(
                    "draw_limit: {} drawings on screen; clear first",
                    self.max_on_screen
                ));
            }
        }
        self.serial += 1;
        let item = make(self.serial, &spec, place);
        self.items.push(item);
        Ok(evicted)
    }

    pub fn erase_id(&mut self, name: &str) -> Option<DrawItem> {
        let i = self.items.iter().position(|it| it.spec.id.as_deref() == Some(name))?;
        Some(self.items.remove(i))
    }

    /// The eraser: every drawing whose bounds touch `rect` goes.
    pub fn erase_rect(&mut self, rect: [f64; 4]) -> Vec<DrawItem> {
        let contains = |x: f64, y: f64| x >= rect[0] && x <= rect[0] + rect[2] && y >= rect[1] && y <= rect[1] + rect[3];
        let intersects = |r: [f64; 4]| {
            r[0] < rect[0] + rect[2] && rect[0] < r[0] + r[2] && r[1] < rect[1] + rect[3] && rect[1] < r[1] + r[3]
        };
        let hit: Vec<String> = self
            .items
            .iter()
            .filter(|it| {
                let p = it.place.rect;
                let grown = [p[0] - 2.0, p[1] - 2.0, p[2] + 4.0, p[3] + 4.0];
                intersects(grown) || contains(it.place.anchor[0], it.place.anchor[1])
            })
            .map(|it| it.id.clone())
            .collect();
        let mut removed = Vec::new();
        self.items.retain(|it| {
            if hit.contains(&it.id) {
                removed.push(it.clone());
                false
            } else {
                true
            }
        });
        removed
    }

    pub fn clear(&mut self) -> usize {
        let n = self.items.len();
        self.items.clear();
        n
    }

    /// Remove drawings whose fade-out finished; returns whether anything went.
    pub fn expire(&mut self, now: f64) -> bool {
        let before = self.items.len();
        self.items.retain(|it| !it.gone(now));
        self.items.len() != before
    }
}

/// The OS overlay seam: a backend mirrors the board on screen. It never posts
/// input; `run_draw` handles every draw verb without going through `Input`.
pub trait DrawBackend {
    /// Mirror the current drawings. `bounds` is the display in global points
    /// (`[x, y, w, h]`); `now` is the session clock in seconds.
    fn sync(&mut self, board: &DrawBoard, bounds: [f64; 4], now: f64) -> Result<(), String>;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map() -> Mapping {
        Mapping {
            region: [100.0, 50.0, 640.0, 400.0],
            frame: [1280, 800],
        }
    }

    #[test]
    fn parses_every_draw_verb_and_options() {
        let p = parse_draw("box", r#"10 10 50 20 "Save" @s color=red keep"#).unwrap();
        assert_eq!(p.shape, DrawShape::Box);
        assert_eq!(p.nums, vec![10, 10, 50, 20]);
        assert_eq!(p.text.as_deref(), Some("Save"));
        assert_eq!(p.id.as_deref(), Some("s"));
        assert_eq!(p.color.as_deref(), Some("red"));
        assert!(p.keep);

        assert_eq!(parse_draw("rect", "1 1 5 5").unwrap().shape, DrawShape::Box);
        assert_eq!(parse_draw("oval", "1 1 5 5").unwrap().shape, DrawShape::Ellipse);
        assert_eq!(parse_draw("badge", "2 40 40 \"Then\"").unwrap().step, Some(2));
        assert_eq!(parse_draw("highlighter", "5 5 39 0").unwrap().shape, DrawShape::Marker);

        let arrow = parse_draw("arrow", r#"10 80 40 18 "Go" straight width=3"#).unwrap();
        assert_eq!(arrow.nums, vec![10, 80, 40, 18]);
        assert_eq!(arrow.text.as_deref(), Some("Go"));
        assert!(arrow.straight && arrow.width == Some(3));

        let circle = parse_draw("circle", "40 18 12").unwrap();
        assert_eq!((circle.nums.as_slice(), circle.text.as_deref()), (&[40, 18, 12][..], None));

        let pen = parse_draw("pen", "10 10 20 0 0 20 speed=fast width=3").unwrap();
        assert_eq!(pen.nums, vec![10, 10, 20, 0, 0, 20]);
        assert_eq!(pen.speed, Some(1600));

        let stroke = parse_draw("stroke", "1 1 20 20 40 5 speed=slow").unwrap();
        assert_eq!(stroke.nums.len(), 6);
        assert_eq!(stroke.speed, Some(300));

        let label = parse_draw("label", r#"30 30 "Here" icon=star.fill blue"#).unwrap();
        assert_eq!(label.text.as_deref(), Some("Here"));
        assert_eq!(label.color.as_deref(), Some("blue"));
        assert_eq!(label.icon.as_deref(), Some("star.fill"));

        let answer = parse_draw("answer", "\"## Steps\\n1. Open\"").unwrap();
        assert_eq!(answer.text.as_deref(), Some("## Steps\n1. Open"));
        assert!(parse_draw("answer", "the menu is at the top").unwrap().text.is_some());
        let at = parse_draw("answer", r#"30 40 "hi""#).unwrap();
        assert_eq!(at.nums, vec![30, 40]);

        let erase = parse_draw("erase", "@s").unwrap();
        assert_eq!(erase.id.as_deref(), Some("s"));
        assert_eq!(parse_draw("erase", "0 0 10 10").unwrap().nums, vec![0, 0, 10, 10]);
        assert_eq!(parse_draw("clear", "").unwrap().shape, DrawShape::Clear);

        let card = parse_draw("card", r#"30 30 "Line one\nLine two""#).unwrap();
        assert_eq!(card.text.as_deref(), Some("Line one\nLine two"));
        assert_eq!(parse_draw("text", r#"10 10 "hi""#).unwrap().shape, DrawShape::Text);
        assert_eq!(parse_draw("line", "0 0 50 50").unwrap().shape, DrawShape::Line);
        assert_eq!(parse_draw("marker", "5 5 40 0").unwrap().shape, DrawShape::Marker);
    }

    #[test]
    fn parses_element_draw_lines() {
        let b = parse_draw("box", r#"#2 "Search" color=#ff3b30cc"#).unwrap();
        assert_eq!(b.element, Some(2));
        assert_eq!(b.text.as_deref(), Some("Search"));
        assert!(b.nums.is_empty());
        let s = parse_draw("step", r#"3 #1 "Type""#).unwrap();
        assert_eq!((s.step, s.element, s.text.as_deref()), (Some(3), Some(1), Some("Type")));
        let a = parse_draw("answer", r#"#1 "That one""#).unwrap();
        assert_eq!((a.element, a.text.as_deref()), (Some(1), Some("That one")));
        assert!(parse_draw("line", "#1").is_err(), "line takes coordinates, not #N");
        assert!(parse_draw("box", r#"#1 "x""#).unwrap().element == Some(1));
        assert!(parse_draw("box", "").is_err());
    }

    #[test]
    fn rejects_malformed_draw_lines() {
        for bad in [
            "box 1 1 0 5",
            "box 1 1 5",
            "box 1 1 5 5 frobnicate",
            "box 1 1 5 5 color=chartreuse",
            "box 1 1 5 5 @no!",
            "step 0 5 5",
            "step 100 5 5",
            "line 1 1 1 1",
            "label 5 5",
            "line 0 0 5 5 width=30",
            "pen 1 1 2 2 speed=9",
            "box 1 1 5 5 speed=fast",
            "label 5 5 \"open",
            "erase 1 1 5 5 @x",
            "circle 1 1 -4",
            "clear now",
        ] {
            assert!(parse_draw(bad.split_whitespace().next().unwrap(), bad.split_once(' ').map(|x| x.1).unwrap_or("")).is_err(), "{bad}");
        }
        let long_text = "x".repeat(121);
        assert!(parse_draw("label", &format!("5 5 \"{long_text}\"")).is_err());
        let long_stroke = std::iter::repeat_n("1 1", 49).collect::<Vec<_>>().join(" ");
        assert!(parse_draw("stroke", &long_stroke).is_err());
        let long_pen = std::iter::repeat_n("1 0", 65).collect::<Vec<_>>().join(" ");
        assert!(parse_draw("pen", &format!("1 1 {long_pen}")).is_err());
    }

    #[test]
    fn places_shapes_in_global_points() {
        let m = map();
        let bounds = [100.0, 50.0, 640.0, 400.0];
        let b = parse_draw("box", "100 100 200 100").unwrap();
        let p = place(&b, &m, bounds).unwrap();
        // scale 0.5 both axes, frame pixel 100 -> region 100 + 50
        assert!((p.rect[0] - 150.0).abs() < 0.01 && (p.rect[1] - 100.0).abs() < 0.01);
        assert!((p.rect[2] - 100.0).abs() < 0.01 && (p.rect[3] - 50.0).abs() < 0.01);

        let c = parse_draw("circle", "640 400 40").unwrap();
        let p = place(&c, &m, bounds).unwrap();
        assert!((p.rect[0] + p.rect[2] / 2.0 - 420.25).abs() < 0.01);
        assert!((p.rect[2] - 40.0).abs() < 0.01);

        let a = parse_draw("arrow", "10 80 40 18").unwrap();
        let p = place(&a, &m, bounds).unwrap();
        assert_eq!(p.points.len(), 2);
        assert_eq!(p.anchor, p.points[0]);

        let pen = parse_draw("pen", "100 100 20 0 0 20").unwrap();
        let p = place(&pen, &m, bounds).unwrap();
        assert_eq!(p.points.len(), 3);
        assert!((p.points[2][1] - 110.25).abs() < 0.01);

        // Element shapes use the element's global rect.
        let el = [200.0, 100.0, 80.0, 30.0];
        let boxed = place_on_element(&parse_draw("box", "#1").unwrap(), el, bounds).unwrap();
        assert_eq!(boxed.rect, [196.0, 96.0, 88.0, 38.0]);
        let circ = place_on_element(&parse_draw("circle", "#1").unwrap(), el, bounds).unwrap();
        assert!(circ.rect[2] > 80.0);
        let arrow = place_on_element(&parse_draw("arrow", "#1").unwrap(), el, bounds).unwrap();
        assert_eq!(arrow.points.len(), 2);
        let step = place_on_element(&parse_draw("step", "1 #1").unwrap(), el, bounds).unwrap();
        assert_eq!(step.anchor, [196.0, 115.0]);
        assert!(place_on_element(&parse_draw("pen", "1 1 2 2").unwrap(), el, bounds).is_none());
    }

    #[test]
    fn board_replaces_erases_limits_and_expires() {
        let m = map();
        let bounds = [100.0, 50.0, 640.0, 400.0];
        let mut b = DrawBoard::new();
        let add = |board: &mut DrawBoard, line: &str, now: f64| {
            let (verb, rest) = line.split_once(' ').unwrap();
            let spec = parse_draw(verb, rest).unwrap();
            let place = place(&spec, &m, bounds).unwrap();
            board.add(spec, place, now, false)
        };
        add(&mut b, r#"box 10 10 50 20 @s"#, 0.0).unwrap();
        add(&mut b, "circle 40 18 12", 0.0).unwrap();
        assert_eq!(b.items().len(), 2);
        // Same @id replaces, keeps its slot.
        add(&mut b, r#"box 20 20 50 20 @s keep"#, 1.0).unwrap();
        assert_eq!(b.items().len(), 2);
        assert_eq!(b.kept(), 1);
        assert_eq!(b.items()[0].spec.nums[0], 20);
        assert!(b.items()[0].until.is_none());

        // Expiry fades non-kept drawings, kept ones stay.
        assert!(!b.expire(LIFE_S + 0.5)); // circle starts fading at 6.0, gone at 6.8
        assert!(b.expire(LIFE_S + FADE_S + 0.1));
        assert_eq!(b.items().len(), 1);
        assert_eq!(b.items()[0].spec.id.as_deref(), Some("s"));

        // Erase by @id and by touching rect.
        add(&mut b, r#"circle 40 18 12 @c"#, 2.0).unwrap();
        assert!(b.erase_id("c").is_some());
        assert_eq!(b.items().len(), 1);
        let box_rect = b.items()[0].place.rect;
        assert_eq!(b.erase_rect(box_rect).len(), 1);
        assert!(b.is_empty());

        // Limits: 8 kept, then draw_limit; 24 on screen evicts oldest non-kept.
        let mut lim = DrawBoard::new();
        for i in 0..MAX_KEPT {
            add(&mut lim, &format!("box 10 10 5 5 @k{i} keep"), 0.0).unwrap();
        }
        let e = add(&mut lim, "box 10 10 5 5 @k8 keep", 0.0).unwrap_err();
        assert!(e.starts_with("draw_limit"), "{e}");
        let mut screen = DrawBoard::new();
        for _ in 0..MAX_ON_SCREEN {
            add(&mut screen, "box 10 10 5 5", 0.0).unwrap();
        }
        let evicted = add(&mut screen, "box 10 10 5 5", 0.0).unwrap();
        assert_eq!(evicted.len(), 1);
        assert_eq!(screen.items().len(), MAX_ON_SCREEN);
        assert_eq!(screen.clear(), MAX_ON_SCREEN);
        assert!(screen.is_empty());
    }
}
