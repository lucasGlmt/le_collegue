//! Draws charts as SVG, then as an image.

use std::fmt::Write;
use std::sync::{Arc, LazyLock};

use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::{Options, Tree, fontdb};

use crate::{Chart, Kind};

/// Size of a chart, in points. Images have twice as many pixels.
pub const WIDTH: f32 = 720.0;
/// See [`WIDTH`].
pub const HEIGHT: f32 = 400.0;
const SCALE: f32 = 2.0;

/// The background: the one of messages in the app.
pub const SURFACE: &str = "#23262d";
const TEXT: &str = "#f3f4f6";
const MUTED: &str = "#a3a9b6";
const GRID: &str = "#373b45";
/// Always in this order, which was checked for color blindness on this background.
const COLORS: [&str; crate::MAX_SERIES] = ["#338ced", "#e76624", "#00a888", "#d28e05"];

const FONT_SIZE: f64 = 13.0;
/// Average width of a character, compared to the size of the font.
const CHAR: f64 = 0.58;
/// Below this number of bars, each one has its value.
const MAX_LABELED: usize = 12;

static FONTS: LazyLock<Arc<fontdb::Database>> = LazyLock::new(|| {
    let mut fonts = fontdb::Database::new();
    fonts.load_font_data(include_bytes!("../fonts/Inter-Regular.ttf").to_vec());
    Arc::new(fonts)
});

/// Where the values are drawn.
struct Plot {
    left: f64,
    right: f64,
    top: f64,
    bottom: f64,
    low: f64,
    high: f64,
}

impl Plot {
    fn y(&self, value: f64) -> f64 {
        let share = (value - self.low) / (self.high - self.low);
        self.bottom - share * (self.bottom - self.top)
    }

    fn width(&self) -> f64 {
        self.right - self.left
    }
}

/// The lines to read values from.
struct Scale {
    low: f64,
    high: f64,
    step: f64,
}

impl Scale {
    /// Finds round values around these ones.
    fn around(mut low: f64, mut high: f64, is_from_zero: bool) -> Self {
        // Unless they are all far from zero.
        if is_from_zero || (low > 0.0 && low < high / 2.0) || (high < 0.0 && high > low / 2.0) {
            low = low.min(0.0);
            high = high.max(0.0);
        }
        if high - low <= high.abs().max(low.abs()) * 1e-9 {
            let margin = if high == 0.0 { 1.0 } else { high.abs() * 0.1 };
            low -= if low >= 0.0 { margin.min(low) } else { margin };
            high += margin;
        }
        let rough = (high - low) / 4.0;
        let power = 10_f64.powf(rough.log10().floor());
        let step = [1.0, 2.0, 2.5, 5.0]
            .into_iter()
            .map(|step| step * power)
            .find(|step| *step >= rough * 0.999)
            .unwrap_or(10.0 * power);
        Self {
            low: (low / step + 1e-6).floor() * step,
            high: (high / step - 1e-6).ceil() * step,
            step,
        }
    }

    fn values(&self) -> impl Iterator<Item = f64> {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // About 5.
        let count = ((self.high - self.low) / self.step).round() as u32;
        (0..=count).map(|i| self.low + f64::from(i) * self.step)
    }
}

/// How numbers of this size are shortened.
fn prefix(size: f64) -> (f64, &'static str) {
    match size {
        size if size >= 1e12 => (1e12, "T"),
        size if size >= 1e9 => (1e9, "G"),
        size if size >= 1e6 => (1e6, "M"),
        size if size >= 1e4 => (1e3, "k"),
        _ => (1.0, ""),
    }
}

/// Writes a number with the digits that matter at this precision.
fn number(value: f64, precision: f64, size: f64, unit: &str) -> String {
    let (scale, prefix) = if value == 0.0 {
        (1.0, "")
    } else {
        prefix(size)
    };
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // At most 12.
    let decimals = (1.0 - (precision / scale).log10().floor()).clamp(0.0, 12.0) as usize;
    let mut text = format!("{:.decimals$}", value / scale);
    if text.contains('.') {
        text = text.trim_end_matches('0').trim_end_matches('.').into();
    }
    if text == "-0" {
        text = "0".into();
    }
    let space = if unit.is_empty() || unit == "%" {
        ""
    } else {
        " "
    };
    format!("{text}{prefix}{space}{unit}")
}

/// An estimate.
#[allow(clippy::cast_precision_loss)] // Short texts.
fn width_of(text: &str, size: f64) -> f64 {
    text.chars().count() as f64 * size * CHAR
}

fn escaped(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.trim().chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            c if c.is_whitespace() => escaped.push(' '),
            // Emojis are not in the font.
            '\u{200d}' | '\u{2600}'..='\u{27bf}' | '\u{fe0f}' | '\u{10000}'.. => {}
            // Forbidden in XML.
            c if c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}') => {}
            c => escaped.push(c),
        }
    }
    escaped
}

/// Cuts what would be wider than this.
fn cut(text: &str, size: f64, width: f64) -> String {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // A small number.
    let max = (width / (size * CHAR)) as usize;
    if text.chars().count() <= max {
        return text.into();
    }
    let kept: String = text.chars().take(max.saturating_sub(1)).collect();
    format!("{}…", kept.trim_end())
}

struct Drawing(String);

impl Drawing {
    fn text(&mut self, x: f64, y: f64, size: f64, color: &str, anchor: &str, text: &str) {
        let text = escaped(text);
        self.add(format_args!(
            r#"<text x="{x:.1}" y="{y:.1}" font-size="{size}" fill="{color}" text-anchor="{anchor}">{text}</text>"#
        ));
    }

    fn line(&mut self, plot: &Plot, y: f64, color: &str) {
        let (left, right) = (plot.left, plot.right);
        self.add(format_args!(
            r#"<path d="M{left:.1} {y:.1}H{right:.1}" stroke="{color}"/>"#
        ));
    }

    fn dot(&mut self, (x, y): (f64, f64), color: &str) {
        self.add(format_args!(
            r#"<circle cx="{x:.1}" cy="{y:.1}" r="4" fill="{color}" stroke="{SURFACE}" stroke-width="2"/>"#
        ));
    }

    fn add(&mut self, element: std::fmt::Arguments<'_>) {
        // Writing in a string can't fail.
        let _ = writeln!(self.0, "{element}");
    }
}

impl Chart {
    /// Draws it as SVG. It holds no address, so nothing is loaded to show it.
    fn svg(&self) -> String {
        let known = || self.series.iter().flat_map(|s| s.values.iter().flatten());
        let low = known().copied().fold(f64::INFINITY, f64::min);
        let high = known().copied().fold(f64::NEG_INFINITY, f64::max);
        let scale = Scale::around(low, high, self.kind == Kind::Bar);
        let size = scale.high.abs().max(scale.low.abs());
        let unit = self.unit.trim();
        let ticks: Vec<_> = scale
            .values()
            .map(|value| (value, number(value, scale.step, size, unit)))
            .collect();
        let widest = ticks
            .iter()
            .map(|(_, text)| width_of(text, FONT_SIZE))
            .fold(0.0, f64::max);

        let (width, height) = (f64::from(WIDTH), f64::from(HEIGHT));
        let has_legend = self.series.len() > 1;
        let plot = Plot {
            left: (28.0 + widest).min(width / 3.0),
            right: width - 24.0,
            top: if has_legend { 86.0 } else { 62.0 },
            bottom: height - 40.0,
            low: scale.low,
            high: scale.high,
        };

        let mut to = Drawing(String::new());
        let title = cut(self.title.trim(), 17.0, width - 40.0);
        to.text(20.0, 32.0, 17.0, TEXT, "start", &title);
        if has_legend {
            self.draw_legend(&mut to, width);
        }
        for (value, text) in &ticks {
            let y = plot.y(*value);
            to.line(&plot, y, GRID);
            to.text(plot.left - 10.0, y + 4.5, FONT_SIZE, MUTED, "end", text);
        }
        match self.kind {
            Kind::Line => self.draw_lines(&mut to, &plot),
            Kind::Bar => self.draw_bars(&mut to, &plot),
        }
        self.draw_labels(&mut to, &plot);
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} {height}" width="{width}" height="{height}" font-family="Inter" fill="none">
<rect width="{width}" height="{height}" fill="{SURFACE}"/>
{}</svg>"#,
            to.0
        )
    }

    fn draw_legend(&self, to: &mut Drawing, width: f64) {
        let mut x = 20.0;
        #[allow(clippy::cast_precision_loss)] // At most 4.
        let room = (width - 40.0) / self.series.len() as f64 - 36.0;
        for (series, color) in self.series.iter().zip(COLORS) {
            let name = cut(series.name.trim(), FONT_SIZE, room);
            to.add(format_args!(
                r#"<rect x="{x:.1}" y="49" width="10" height="10" rx="3" fill="{color}"/>"#
            ));
            to.text(x + 16.0, 58.5, FONT_SIZE, MUTED, "start", &name);
            x += width_of(&name, FONT_SIZE) + 36.0;
        }
    }

    /// The middle of a label.
    #[allow(clippy::cast_precision_loss)] // At most 120.
    fn x(&self, plot: &Plot, index: usize) -> f64 {
        let count = self.labels.len() as f64;
        match self.kind {
            Kind::Line => plot.left + plot.width() * index as f64 / (count - 1.0),
            Kind::Bar => plot.left + plot.width() * (index as f64 + 0.5) / count,
        }
    }

    #[allow(clippy::cast_precision_loss)] // At most 120.
    fn draw_labels(&self, to: &mut Drawing, plot: &Plot) {
        let labels: Vec<_> = self
            .labels
            .iter()
            .map(|label| cut(&label.text(), FONT_SIZE, 150.0))
            .collect();
        let widest = labels
            .iter()
            .map(|label| width_of(label, FONT_SIZE))
            .fold(0.0, f64::max);
        let room = plot.width() / labels.len() as f64;
        // Only some of them when they don't all fit.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let every = ((widest + 12.0) / room).ceil().max(1.0) as usize;
        for (index, label) in labels.iter().enumerate().step_by(every) {
            let half = width_of(label, FONT_SIZE) / 2.0;
            let x = self.x(plot, index).min(f64::from(WIDTH) - 8.0 - half);
            to.text(x, plot.bottom + 24.0, FONT_SIZE, MUTED, "middle", label);
        }
    }

    fn draw_lines(&self, to: &mut Drawing, plot: &Plot) {
        for (series, color) in self.series.iter().zip(COLORS) {
            // A line stops where nothing is known.
            let points: Vec<_> = series
                .values
                .iter()
                .enumerate()
                .map(|(index, value)| value.map(|value| (self.x(plot, index), plot.y(value))))
                .collect();
            for line in points.split(Option::is_none) {
                let line: Vec<_> = line.iter().flatten().copied().collect();
                let (Some(first), Some(last)) = (line.first(), line.last()) else {
                    continue;
                };
                if line.len() == 1 {
                    to.dot(*first, color);
                    continue;
                }
                let mut path = String::new();
                for (index, (x, y)) in line.iter().enumerate() {
                    let _ = write!(path, "{}{x:.1} {y:.1}", if index == 0 { 'M' } else { 'L' });
                }
                if self.series.len() == 1 && plot.low <= 0.0 && plot.high >= 0.0 {
                    let zero = plot.y(0.0);
                    to.add(format_args!(
                        r#"<path d="{path}L{:.1} {zero:.1}L{:.1} {zero:.1}Z" fill="{color}" fill-opacity="0.14"/>"#,
                        last.0, first.0
                    ));
                }
                to.add(format_args!(
                    r#"<path d="{path}" stroke="{color}" stroke-width="2.5" stroke-linejoin="round" stroke-linecap="round"/>"#
                ));
            }
            if let Some(last) = points.iter().rev().find_map(|point| *point) {
                to.dot(last, color);
            }
        }
    }

    #[allow(clippy::cast_precision_loss)] // At most 120.
    fn draw_bars(&self, to: &mut Drawing, plot: &Plot) {
        const GAP: f64 = 2.0;
        let count = self.series.len() as f64;
        let room = plot.width() / self.labels.len() as f64 * 0.76;
        let width = ((room - GAP * (count - 1.0)) / count).clamp(1.0, 56.0);
        let group = width * count + GAP * (count - 1.0);
        let zero = plot.y(0.0);
        let is_labeled = self.labels.len() * self.series.len() <= MAX_LABELED;
        for (position, (series, color)) in self.series.iter().zip(COLORS).enumerate() {
            for (index, value) in series.values.iter().enumerate() {
                let Some(value) = *value else {
                    continue;
                };
                let left = self.x(plot, index) - group / 2.0 + position as f64 * (width + GAP);
                let right = left + width;
                let y = plot.y(value);
                // Round at the end, whichever side it is on.
                let round = 4_f64.min(width / 2.0).min((zero - y).abs());
                let inside = if value < 0.0 { y - round } else { y + round };
                to.add(format_args!(
                    r#"<path d="M{left:.1} {zero:.1}V{inside:.1}Q{left:.1} {y:.1} {:.1} {y:.1}H{:.1}Q{right:.1} {y:.1} {right:.1} {inside:.1}V{zero:.1}Z" fill="{color}"/>"#,
                    left + round,
                    right - round
                ));
                if is_labeled {
                    let y = if value < 0.0 { y + 17.0 } else { y - 7.0 };
                    let precision = value.abs().max(f64::MIN_POSITIVE) / 100.0;
                    let text = number(value, precision, value.abs(), "");
                    to.text(
                        f64::midpoint(left, right),
                        y,
                        FONT_SIZE,
                        TEXT,
                        "middle",
                        &text,
                    );
                }
            }
        }
        to.line(plot, zero, MUTED);
    }

    /// Draws it as a PNG image.
    ///
    /// # Errors
    ///
    /// Never in practice: it was checked.
    pub fn png(&self) -> Result<Vec<u8>, String> {
        let options = Options {
            fontdb: Arc::clone(&FONTS),
            ..Options::default()
        };
        let tree = Tree::from_str(&self.svg(), &options).map_err(|error| error.to_string())?;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // Constants.
        let size = ((WIDTH * SCALE) as u32, (HEIGHT * SCALE) as u32);
        let mut image = Pixmap::new(size.0, size.1).ok_or("no size")?;
        let transform = Transform::from_scale(SCALE, SCALE);
        resvg::render(&tree, transform, &mut image.as_mut());
        image.encode_png().map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ticks(low: f64, high: f64, is_from_zero: bool) -> Vec<String> {
        let scale = Scale::around(low, high, is_from_zero);
        let size = scale.high.abs().max(scale.low.abs());
        let show = |value| number(value, scale.step, size, "");
        scale.values().map(show).collect()
    }

    #[test]
    fn values_are_read_on_round_lines() {
        assert_eq!(ticks(3.0, 97.0, false), ["0", "25", "50", "75", "100"]);
        assert_eq!(ticks(0.0, 1.0, false), ["0", "0.25", "0.5", "0.75", "1"]);
        assert_eq!(ticks(96.0, 98.0, false)[0], "96");
        assert_eq!(ticks(96.0, 98.0, true)[0], "0");
        assert_eq!(ticks(-3.0, 5.0, true), ["-4", "-2", "0", "2", "4", "6"]);
        assert_eq!(ticks(0.0, 0.0, true), ["0", "0.25", "0.5", "0.75", "1"]);
        assert_eq!(
            ticks(0.0, 2_000_000.0, true),
            ["0", "0.5M", "1M", "1.5M", "2M"]
        );
        for (low, high) in [
            (5.0, 5.0),
            (-1e18, 1e18),
            (1e-12, 3e-12),
            (1e17, 1e17 + 16.0),
        ] {
            let count = ticks(low, high, false).len();
            assert!((2..=8).contains(&count), "{low} {high}: {count}");
        }
    }

    #[test]
    fn numbers_have_a_unit() {
        assert_eq!(number(42.0, 10.0, 100.0, "%"), "42%");
        assert_eq!(number(12_300.0, 100.0, 20_000.0, "req/s"), "12.3k req/s");
    }

    #[test]
    fn charts_are_drawn() {
        for kind in ["line", "bar"] {
            let chart = Chart::parse(&format!(
                r#"{{"type":"{kind}","title":"<a href=\"x\"> & \u0001📈","unit":"ms",
                    "labels":["é","b","c","d"],
                    "series":[{{"name":"A","values":[1,null,-3,4]}},
                              {{"name":"B","values":[null,2,0,null]}}]}}"#
            ))
            .unwrap();
            let svg = chart.svg();
            assert!(svg.contains("&lt;a href=\"x\"&gt; &amp;"), "{svg}");
            assert!(!svg.contains('📈'));
            assert!(!svg.contains("NaN") && !svg.contains("inf"), "{svg}");
            let png = chart.png().unwrap();
            assert!(png.starts_with(b"\x89PNG") && png.len() > 5_000);
        }
    }
}
