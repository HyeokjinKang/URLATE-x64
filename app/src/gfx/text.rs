//! Text shaping, glyph rasterizing and the glyph atlas.

use super::canvas::{Canvas, Paint};
use super::color::Color;
use super::dwrite::SystemFonts;
use ab_glyph_rasterizer::{Point, Rasterizer, point};
use rustybuzz::ttf_parser::{GlyphId, OutlineBuilder};
use rustybuzz::{Face, Feature, UnicodeBuffer, Variation, ttf_parser::Tag};
use std::collections::HashMap;
use std::sync::Arc;

pub const ATLAS_SIZE: u32 = 2048;
const MAX_ATLAS_SIZE: u32 = 4096;
const MAX_GLYPH_SIZE: f32 = 512.0;
const GLYPH_PAD: u32 = 1;
const SUBPIXEL_STEPS: f32 = 4.0;
const LAYOUT_CACHE: usize = 4096;
/// First font index that belongs to a system font.
const SYSTEM_FONT: usize = 1000;
/// Samples per pixel along each axis for widened letters
const WIDE_SAMPLES: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Family {
    Montserrat,
    Metropolis,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// What `y` stands for. The offsets are those Chrome gives the bundled fonts on a canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Baseline {
    Top,
    Middle,
    Alphabetic,
    Bottom,
    /// Center of a line on a web page, which is also that of the capital letters
    Line,
}

#[derive(Debug, Clone, Copy)]
pub struct Style {
    pub family: Family,
    pub weight: u16,
    pub size: f32,
    pub color: Color,
    pub align: Align,
    pub baseline: Baseline,
    /// Extra space after every letter, in px
    pub spacing: f32,
    /// Digits of equal width
    pub tabular: bool,
    /// Px added around the letters, for an outline
    pub grow: f32,
}

impl Style {
    pub const fn new(family: Family, weight: u16, size: f32, color: Color) -> Self {
        Self {
            family,
            weight,
            size,
            color,
            align: Align::Left,
            baseline: Baseline::Line,
            spacing: 0.0,
            tabular: false,
            grow: 0.0,
        }
    }

    /// Distance from `y` to the baseline for a font size of 1
    const fn drop(&self) -> f32 {
        match (self.baseline, self.family) {
            (Baseline::Top, _) => 0.794,
            (Baseline::Middle, _) => 0.294,
            (Baseline::Alphabetic, _) => 0.0,
            (Baseline::Bottom, _) => -0.206,
            (Baseline::Line, Family::Montserrat) => 0.35,
            (Baseline::Line, Family::Metropolis) => 0.295,
        }
    }

    pub const fn align(self, align: Align) -> Self {
        Self { align, ..self }
    }

    pub const fn center(self) -> Self {
        self.align(Align::Center)
    }

    pub const fn right(self) -> Self {
        self.align(Align::Right)
    }

    pub const fn baseline(self, baseline: Baseline) -> Self {
        Self { baseline, ..self }
    }

    pub const fn color(self, color: Color) -> Self {
        Self { color, ..self }
    }

    pub const fn weight(self, weight: u16) -> Self {
        Self { weight, ..self }
    }

    pub const fn size(self, size: f32) -> Self {
        Self { size, ..self }
    }

    pub const fn spacing(self, spacing: f32) -> Self {
        Self { spacing, ..self }
    }

    pub const fn tabular(self) -> Self {
        Self { tabular: true, ..self }
    }

    pub const fn grow(self, grow: f32) -> Self {
        Self { grow, ..self }
    }
}

/* ---- Bundled fonts --------------------------------------------------------- */

macro_rules! font {
    ($name:literal) => {
        include_bytes!(concat!("../../assets/fonts/", $name, ".ttf"))
    };
}

/// Variable fonts, and the weights that are taken from them
const MONTSERRAT: &[u8] = font!("Montserrat");
const JAPANESE: &[u8] = font!("Japanese");
const WEIGHTS: [u16; 9] = [100, 200, 300, 400, 500, 600, 700, 800, 900];
const METROPOLIS: [(u16, &[u8]); 7] = [
    (200, font!("Metropolis-ExtraLight")),
    (300, font!("Metropolis-Light")),
    (400, font!("Metropolis-Regular")),
    (500, font!("Metropolis-Medium")),
    (600, font!("Metropolis-SemiBold")),
    (700, font!("Metropolis-Bold")),
    (800, font!("Metropolis-ExtraBold")),
];
const PRETENDARD: [(u16, &[u8]); 6] = [
    (300, font!("Hangul-Light")),
    (400, font!("Hangul-Regular")),
    (500, font!("Hangul-Medium")),
    (600, font!("Hangul-SemiBold")),
    (700, font!("Hangul-Bold")),
    (800, font!("Hangul-ExtraBold")),
];

/// Groups of the bundled fonts. The first two are the families of a style.
const GROUP_HANGUL: u8 = 2;
const GROUP_JAPANESE: u8 = 3;

struct Bundled {
    group: u8,
    weight: u16,
    face: Face<'static>,
}

/* ---- Outlines --------------------------------------------------------------- */

#[derive(Debug, Clone, Copy)]
pub enum Segment {
    Move(f32, f32),
    Line(f32, f32),
    Quad(f32, f32, f32, f32),
    Cubic(f32, f32, f32, f32, f32, f32),
    Close,
}

/// Glyph outline in em units with y pointing down.
#[derive(Debug, Clone, Default)]
pub struct Outline(pub Vec<Segment>);

struct OutlineSink<'a> {
    out: &'a mut Outline,
    scale: f32,
}

impl OutlineBuilder for OutlineSink<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.out.0.push(Segment::Move(x * self.scale, -y * self.scale));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.out.0.push(Segment::Line(x * self.scale, -y * self.scale));
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let s = self.scale;
        self.out.0.push(Segment::Quad(x1 * s, -y1 * s, x * s, -y * s));
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let s = self.scale;
        self.out.0.push(Segment::Cubic(x1 * s, -y1 * s, x2 * s, -y2 * s, x * s, -y * s));
    }

    fn close(&mut self) {
        self.out.0.push(Segment::Close);
    }
}

impl Outline {
    fn bounds(&self) -> Option<[f32; 4]> {
        let mut bounds = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
        let mut include = |x: f32, y: f32| {
            bounds = [bounds[0].min(x), bounds[1].min(y), bounds[2].max(x), bounds[3].max(y)];
        };
        for segment in &self.0 {
            match *segment {
                Segment::Move(x, y) | Segment::Line(x, y) => include(x, y),
                Segment::Quad(x1, y1, x, y) => {
                    include(x1, y1);
                    include(x, y);
                }
                Segment::Cubic(x1, y1, x2, y2, x, y) => {
                    include(x1, y1);
                    include(x2, y2);
                    include(x, y);
                }
                Segment::Close => {}
            }
        }
        (bounds[2] > bounds[0] && bounds[3] > bounds[1]).then_some(bounds)
    }

    fn rasterize(&self, size: f32, shift: f32) -> Option<Bitmap> {
        let [x0, y0, x1, y1] = self.bounds()?;
        let left = (x0 * size + shift).floor();
        let top = (y0 * size).floor();
        let width = ((x1 * size + shift).ceil() - left) as usize;
        let height = ((y1 * size).ceil() - top) as usize;
        let mut raster = Rasterizer::new(width + 1, height + 1);
        let at = |x: f32, y: f32| -> Point { point(x * size + shift - left, y * size - top) };
        let (mut start, mut last) = (point(0.0, 0.0), point(0.0, 0.0));
        for segment in &self.0 {
            match *segment {
                Segment::Move(x, y) => {
                    start = at(x, y);
                    last = start;
                }
                Segment::Line(x, y) => {
                    let to = at(x, y);
                    raster.draw_line(last, to);
                    last = to;
                }
                Segment::Quad(x1, y1, x, y) => {
                    let to = at(x, y);
                    raster.draw_quad(last, at(x1, y1), to);
                    last = to;
                }
                Segment::Cubic(x1, y1, x2, y2, x, y) => {
                    let to = at(x, y);
                    raster.draw_cubic(last, at(x1, y1), at(x2, y2), to);
                    last = to;
                }
                Segment::Close => {
                    if last != start {
                        raster.draw_line(last, start);
                    }
                    last = start;
                }
            }
        }
        let (width, height) = raster.dimensions();
        let mut pixels = vec![0; width * height];
        raster.for_each_pixel(|i, coverage| pixels[i] = (coverage.clamp(0.0, 1.0) * 255.0).round() as u8);
        Some(Bitmap { left, top, width: width as u32, height: height as u32, pixels })
    }

    /// The same with `grow` px added around the shape.
    fn rasterize_wide(&self, size: f32, shift: f32, grow: f32) -> Option<Bitmap> {
        let samples = WIDE_SAMPLES as f32;
        let fine = self.rasterize(size * samples, shift * samples)?;
        let reach = grow * samples;
        let near = reach.ceil() as i32;
        let round: Vec<(i32, i32)> = (-near..=near)
            .flat_map(|dy| (-near..=near).map(move |dx| (dx, dy)))
            .filter(|(dx, dy)| (*dx as f32).hypot(*dy as f32) <= reach)
            .collect();
        let left = ((fine.left - reach) / samples).floor();
        let top = ((fine.top - reach) / samples).floor();
        let width = ((fine.left + fine.width as f32 + reach) / samples - left).ceil() as usize;
        let height = ((fine.top + fine.height as f32 + reach) / samples - top).ceil() as usize;
        let (x0, y0) = ((fine.left - left * samples) as i32, (fine.top - top * samples) as i32);

        let (fine_width, fine_height) = (width * WIDE_SAMPLES, height * WIDE_SAMPLES);
        let mut grown = vec![0u8; fine_width * fine_height];
        for (i, level) in fine.pixels.iter().enumerate().filter(|(_, level)| **level > 0) {
            let (x, y) = (x0 + (i as u32 % fine.width) as i32, y0 + (i as u32 / fine.width) as i32);
            for (dx, dy) in &round {
                let (x, y) = (x + dx, y + dy);
                if x >= 0 && y >= 0 && (x as usize) < fine_width && (y as usize) < fine_height {
                    let pixel = &mut grown[y as usize * fine_width + x as usize];
                    *pixel = (*pixel).max(*level);
                }
            }
        }
        let pixels = (0..width * height)
            .map(|i| {
                let (x, y) = (i % width * WIDE_SAMPLES, i / width * WIDE_SAMPLES);
                let rows = (y..y + WIDE_SAMPLES).map(|y| &grown[y * fine_width + x..][..WIDE_SAMPLES]);
                let sum: usize = rows.flatten().map(|level| usize::from(*level)).sum();
                (sum / (WIDE_SAMPLES * WIDE_SAMPLES)) as u8
            })
            .collect();
        Some(Bitmap { left, top, width: width as u32, height: height as u32, pixels })
    }
}

struct Bitmap {
    left: f32,
    top: f32,
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

/* ---- Layout ------------------------------------------------------------------- */

#[derive(Debug, Clone, Copy)]
struct Placed {
    font: usize,
    glyph: u16,
    /// Offsets from the start of the line in em units
    x: f32,
    y: f32,
    /// Letters before this glyph, for letter spacing
    index: u32,
}

#[derive(Debug, Default)]
pub struct Line {
    glyphs: Vec<Placed>,
    width: f32,
    letters: u32,
}

impl Line {
    pub fn width(&self, style: &Style) -> f32 {
        self.width * style.size + style.spacing * self.letters as f32
    }
}

#[derive(PartialEq, Eq, Hash)]
struct LineKey {
    text: String,
    family: Family,
    weight: u16,
    tabular: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct GlyphKey {
    font: usize,
    glyph: u16,
    /// Size in eighths of a pixel
    size: u32,
    shift: u8,
    /// Extra width in eighths of a pixel
    grow: u8,
}

#[derive(Debug, Clone, Copy)]
struct Slot {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    left: f32,
    top: f32,
}

struct Shelf {
    y: u32,
    height: u32,
    used: u32,
}

pub struct Fonts {
    bundled: Vec<Bundled>,
    system: Option<SystemFonts>,
    lines: HashMap<LineKey, Arc<Line>>,
    slots: HashMap<GlyphKey, Option<Slot>>,
    outlines: HashMap<(usize, u16), Arc<Outline>>,
    atlas: Vec<u8>,
    atlas_size: u32,
    shelves: Vec<Shelf>,
    is_full: bool,
    dirty: Option<[u32; 4]>,
    uploaded_to: u64,
}

impl Fonts {
    pub fn new() -> Self {
        let mut bundled = Vec::new();
        for (group, data) in [(Family::Montserrat as u8, MONTSERRAT), (GROUP_JAPANESE, JAPANESE)] {
            for weight in WEIGHTS {
                let mut face = Face::from_slice(data, 0).expect("bundled fonts are valid");
                face.set_variations(&[Variation { tag: Tag::from_bytes(b"wght"), value: f32::from(weight) }]);
                bundled.push(Bundled { group, weight, face });
            }
        }
        for (group, set) in [(Family::Metropolis as u8, &METROPOLIS[..]), (GROUP_HANGUL, &PRETENDARD[..])] {
            for (weight, data) in set {
                let face = Face::from_slice(data, 0).expect("bundled fonts are valid");
                bundled.push(Bundled { group, weight: *weight, face });
            }
        }
        Self {
            bundled,
            system: SystemFonts::new().ok(),
            lines: HashMap::new(),
            slots: HashMap::new(),
            outlines: HashMap::new(),
            atlas: vec![0; (ATLAS_SIZE * ATLAS_SIZE) as usize],
            atlas_size: ATLAS_SIZE,
            shelves: Vec::new(),
            is_full: false,
            dirty: None,
            uploaded_to: 0,
        }
    }

    /// Make room before a frame when the last one filled the atlas.
    pub fn begin(&mut self) {
        if self.lines.len() > LAYOUT_CACHE {
            self.lines.clear();
        }
        if !self.is_full {
            return;
        }
        self.is_full = false;
        self.atlas_size = (self.atlas_size * 2).min(MAX_ATLAS_SIZE);
        self.atlas.clear();
        self.atlas.resize((self.atlas_size * self.atlas_size) as usize, 0);
        self.slots.clear();
        self.shelves.clear();
        self.dirty = None;
        self.uploaded_to = 0;
    }

    pub fn atlas(&self) -> &[u8] {
        &self.atlas
    }

    pub fn atlas_size(&self) -> u32 {
        self.atlas_size
    }

    /// Part of the atlas to upload to `device`, as x, y, width and height.
    pub fn take_dirty(&mut self, device: u64) -> Option<(u32, u32, u32, u32)> {
        if self.uploaded_to != device {
            self.uploaded_to = device;
            self.dirty = None;
            return Some((0, 0, self.atlas_size, self.atlas_size));
        }
        self.dirty.take().map(|[x0, y0, x1, y1]| (x0, y0, x1 - x0, y1 - y0))
    }

    /* ---- Shaping --------------------------------------------------------------- */

    fn bundled_font(&self, group: u8, weight: u16) -> usize {
        self.bundled
            .iter()
            .enumerate()
            .filter(|(_, font)| font.group == group)
            .min_by_key(|(_, font)| font.weight.abs_diff(weight))
            .map_or(0, |(i, _)| i)
    }

    pub fn line(&mut self, text: &str, style: &Style) -> Arc<Line> {
        let key = LineKey { text: text.to_owned(), family: style.family, weight: style.weight, tabular: style.tabular };
        if let Some(line) = self.lines.get(&key) {
            return line.clone();
        }
        let line = Arc::new(self.shape(text, style));
        self.lines.insert(key, line.clone());
        line
    }

    fn shape(&mut self, text: &str, style: &Style) -> Line {
        let primary = self.bundled_font(style.family as u8, style.weight);
        let japanese = self.bundled_font(GROUP_JAPANESE, style.weight);
        let hangul = self.bundled_font(GROUP_HANGUL, style.weight);
        let mut runs: Vec<(Option<usize>, String)> = Vec::new();
        for ch in text.chars() {
            let font =
                [primary, japanese, hangul].into_iter().find(|i| self.bundled[*i].face.glyph_index(ch).is_some());
            match runs.last_mut() {
                Some((last, run)) if *last == font => run.push(ch),
                _ => runs.push((font, ch.to_string())),
            }
        }

        let mut line = Line::default();
        for (font, run) in runs {
            match font {
                Some(font) => self.shape_bundled(&mut line, font, &run, style.tabular),
                None => self.shape_system(&mut line, &run, style.weight),
            }
        }
        line
    }

    fn shape_bundled(&self, line: &mut Line, font: usize, run: &str, tabular: bool) {
        let face = &self.bundled[font].face;
        let em = face.units_per_em() as f32;
        let mut buffer = UnicodeBuffer::new();
        buffer.push_str(run);
        let features = [
            Feature::new(Tag::from_bytes(b"tnum"), u32::from(tabular), ..),
            Feature::new(Tag::from_bytes(b"liga"), 0, ..),
        ];
        let shaped = rustybuzz::shape(face, &features, buffer);
        for (info, position) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
            line.glyphs.push(Placed {
                font,
                glyph: info.glyph_id as u16,
                x: line.width + position.x_offset as f32 / em,
                y: -position.y_offset as f32 / em,
                index: line.letters,
            });
            line.width += position.x_advance as f32 / em;
            line.letters += 1;
        }
    }

    fn shape_system(&mut self, line: &mut Line, run: &str, weight: u16) {
        for ch in run.chars() {
            if let Some((font, glyph, advance)) = self.system.as_mut().and_then(|s| s.glyph(ch, weight)) {
                line.glyphs.push(Placed {
                    font: SYSTEM_FONT + font,
                    glyph,
                    x: line.width,
                    y: 0.0,
                    index: line.letters,
                });
                line.width += advance;
            } else {
                line.width += 0.5;
            }
            line.letters += 1;
        }
    }

    pub fn measure(&mut self, text: &str, style: &Style) -> f32 {
        self.line(text, style).width(style)
    }

    /// Split a paragraph into lines no wider than `width`.
    pub fn wrap(&mut self, text: &str, style: &Style, width: f32) -> Vec<String> {
        let mut lines = Vec::new();
        for paragraph in text.split('\n') {
            let mut line = String::new();
            for part in break_parts(paragraph) {
                let joined = format!("{line}{part}");
                if !line.is_empty() && self.measure(joined.trim_end(), style) > width {
                    lines.push(line.trim_end().to_owned());
                    line = part.trim_start().to_owned();
                } else {
                    line = joined;
                }
            }
            lines.push(line.trim_end().to_owned());
        }
        lines
    }

    /// Cut the text with an ellipsis when it is wider than `width`.
    pub fn ellipsize(&mut self, text: &str, style: &Style, width: f32) -> String {
        if self.measure(text, style) <= width {
            return text.to_owned();
        }
        let chars: Vec<char> = text.chars().collect();
        let mut low = 0;
        let mut high = chars.len();
        let cut = |n: usize| format!("{}…", chars[..n].iter().collect::<String>().trim_end());
        while low < high {
            let middle = (low + high).div_ceil(2);
            if self.measure(&cut(middle), style) <= width {
                low = middle;
            } else {
                high = middle - 1;
            }
        }
        cut(low)
    }

    /// Outlines of a line at `style.size`, starting at the origin on the baseline.
    pub fn outline_of(&mut self, text: &str, style: &Style) -> (Vec<Segment>, f32) {
        let line = self.line(text, style);
        let mut out = Vec::new();
        for placed in &line.glyphs {
            let (dx, dy) = (placed.x * style.size + style.spacing * placed.index as f32, placed.y * style.size);
            let s = style.size;
            for segment in &self.outline(placed.font, placed.glyph).0 {
                out.push(match *segment {
                    Segment::Move(x, y) => Segment::Move(x * s + dx, y * s + dy),
                    Segment::Line(x, y) => Segment::Line(x * s + dx, y * s + dy),
                    Segment::Quad(x1, y1, x, y) => Segment::Quad(x1 * s + dx, y1 * s + dy, x * s + dx, y * s + dy),
                    Segment::Cubic(x1, y1, x2, y2, x, y) => {
                        Segment::Cubic(x1 * s + dx, y1 * s + dy, x2 * s + dx, y2 * s + dy, x * s + dx, y * s + dy)
                    }
                    Segment::Close => Segment::Close,
                });
            }
        }
        (out, line.width(style))
    }

    /* ---- Atlas ------------------------------------------------------------------- */

    fn outline(&mut self, font: usize, glyph: u16) -> Arc<Outline> {
        if let Some(outline) = self.outlines.get(&(font, glyph)) {
            return outline.clone();
        }
        let mut outline = Outline::default();
        if font < SYSTEM_FONT {
            let face = &self.bundled[font].face;
            let scale = 1.0 / face.units_per_em() as f32;
            face.outline_glyph(GlyphId(glyph), &mut OutlineSink { out: &mut outline, scale });
        } else if let Some(system) = &self.system {
            outline = system.outline(font - SYSTEM_FONT, glyph);
        }
        let outline = Arc::new(outline);
        self.outlines.insert((font, glyph), outline.clone());
        outline
    }

    fn slot(&mut self, key: GlyphKey) -> Option<Slot> {
        if let Some(slot) = self.slots.get(&key) {
            return *slot;
        }
        let outline = self.outline(key.font, key.glyph);
        let (size, shift) = (key.size as f32 / 8.0, f32::from(key.shift) / SUBPIXEL_STEPS);
        let bitmap = match key.grow {
            0 => outline.rasterize(size, shift),
            grow => outline.rasterize_wide(size, shift, f32::from(grow) / 8.0),
        };
        let slot = match bitmap {
            None => None,
            Some(bitmap) => {
                let Some((x, y)) = self.allocate(bitmap.width + GLYPH_PAD, bitmap.height + GLYPH_PAD) else {
                    self.is_full = true;
                    return None;
                };
                let (w, h) = (bitmap.width, bitmap.height);
                for row in 0..h {
                    let from = (row * w) as usize;
                    let to = ((y + row) * self.atlas_size + x) as usize;
                    self.atlas[to..to + w as usize].copy_from_slice(&bitmap.pixels[from..from + w as usize]);
                }
                let [x0, y0, x1, y1] = self.dirty.unwrap_or([x, y, x + w, y + h]);
                self.dirty = Some([x0.min(x), y0.min(y), x1.max(x + w), y1.max(y + h)]);
                Some(Slot { x, y, w, h, left: bitmap.left, top: bitmap.top })
            }
        };
        self.slots.insert(key, slot);
        slot
    }

    fn allocate(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        let size = self.atlas_size;
        let shelf = self
            .shelves
            .iter_mut()
            .filter(|s| s.height >= h && s.height <= h + h / 4 + 4 && s.used + w <= size)
            .min_by_key(|s| s.height);
        if let Some(shelf) = shelf {
            let x = shelf.used;
            shelf.used += w;
            return Some((x, shelf.y));
        }
        let y = self.shelves.last().map_or(0, |s| s.y + s.height);
        if y + h > size || w > size {
            return None;
        }
        self.shelves.push(Shelf { y, height: h, used: w });
        Some((0, y))
    }

    /* ---- Drawing ------------------------------------------------------------------- */

    /// Draw one line and return its width.
    pub fn draw(&mut self, canvas: &mut Canvas, text: &str, x: f32, y: f32, style: &Style) -> f32 {
        self.draw_painted(canvas, text, x, y, style, &Paint::Solid(style.color))
    }

    pub fn draw_painted(
        &mut self,
        canvas: &mut Canvas,
        text: &str,
        x: f32,
        y: f32,
        style: &Style,
        paint: &Paint,
    ) -> f32 {
        if text.is_empty() || style.size <= 0.0 {
            return 0.0;
        }
        let line = self.line(text, style);
        let width = line.width(style);
        if canvas.alpha() <= 0.0 {
            return width;
        }
        let left = match style.align {
            Align::Left => x,
            Align::Center => x - (width - style.spacing) / 2.0,
            Align::Right => x - (width - style.spacing),
        };
        let baseline = y + style.size * style.drop();
        let transform = canvas.current_transform();
        let scale = transform.scale_factor();
        if scale <= 0.0 {
            return width;
        }

        let is_still = transform.is_translation();
        let wanted = style.size * scale;
        let raster =
            if is_still { (wanted * 8.0).round() / 8.0 } else { 2f32.powf((wanted.log2() * 4.0).ceil() / 4.0) }
                .clamp(1.0, MAX_GLYPH_SIZE);
        let raster_key = (raster * 8.0).round() as u32;
        let unit = style.size / (raster_key as f32 / 8.0);
        let grow = (style.grow / unit * 8.0).round().clamp(0.0, 255.0) as u8;
        let atlas = self.atlas_size as f32;

        let mut quads = Vec::with_capacity(line.glyphs.len());
        for placed in &line.glyphs {
            let mut gx = left + placed.x * style.size + style.spacing * placed.index as f32;
            let mut gy = baseline + placed.y * style.size;
            let mut shift = 0;
            if is_still {
                let steps = ((gx + transform.e) * SUBPIXEL_STEPS).round();
                let whole = (steps / SUBPIXEL_STEPS).floor();
                shift = (steps - whole * SUBPIXEL_STEPS) as u8;
                gx = whole - transform.e;
                gy = (gy + transform.f).round() - transform.f;
            }
            let key = GlyphKey { font: placed.font, glyph: placed.glyph, size: raster_key, shift, grow };
            let Some(slot) = self.slot(key) else { continue };
            let (x0, y0) = (gx + slot.left * unit, gy + slot.top * unit);
            quads.push((
                [x0, y0, x0 + slot.w as f32 * unit, y0 + slot.h as f32 * unit],
                [
                    slot.x as f32 / atlas,
                    slot.y as f32 / atlas,
                    (slot.x + slot.w) as f32 / atlas,
                    (slot.y + slot.h) as f32 / atlas,
                ],
            ));
        }
        canvas.glyphs(&quads, paint);
        width
    }
}

fn is_wide(ch: char) -> bool {
    matches!(ch, '\u{1100}'..='\u{11FF}' | '\u{2E80}'..='\u{9FFF}' | '\u{AC00}'..='\u{D7A3}' | '\u{F900}'..='\u{FAFF}' | '\u{FF00}'..='\u{FFEF}')
}

/// Pieces between which a line may break: words, and single CJK letters.
fn break_parts(text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut last: Option<char> = None;
    for (i, ch) in text.char_indices() {
        let can_break = last.is_some_and(|last| {
            (last == ' ' && ch != ' ')
                || (is_wide(last) && (is_wide(ch) || ch.is_alphanumeric()))
                || (is_wide(ch) && last.is_alphanumeric())
        });
        if can_break {
            parts.push(&text[start..i]);
            start = i;
        }
        last = Some(ch);
    }
    parts.push(&text[start..]);
    parts
}
