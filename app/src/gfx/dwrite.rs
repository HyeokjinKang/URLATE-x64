//! Glyphs the bundled fonts lack, taken from the fonts of the system.

use super::text::{Outline, Segment};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::core::{Interface, PCWSTR, Result, implement, w};
use windows_numerics::Vector2;

/// The outline is read at this size and scaled down to 1 em.
const OUTLINE_SIZE: f32 = 1024.0;

pub struct SystemFonts {
    fallback: IDWriteFontFallback,
    collection: IDWriteFontCollection,
    faces: Vec<(IDWriteFontFace, f32)>,
    glyphs: HashMap<(char, u16), Option<(usize, u16, f32)>>,
}

impl SystemFonts {
    pub fn new() -> Result<Self> {
        // SAFETY: plain COM calls on live objects.
        unsafe {
            let factory: IDWriteFactory2 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_ISOLATED)?;
            let mut collection = None;
            factory.GetSystemFontCollection(&mut collection, false)?;
            Ok(Self {
                fallback: factory.GetSystemFontFallback()?,
                collection: collection.ok_or_else(windows::core::Error::empty)?,
                faces: Vec::new(),
                glyphs: HashMap::new(),
            })
        }
    }

    /// Font index, glyph index and advance in em units.
    pub fn glyph(&mut self, ch: char, weight: u16) -> Option<(usize, u16, f32)> {
        if let Some(glyph) = self.glyphs.get(&(ch, weight)) {
            return *glyph;
        }
        let glyph = self.find(ch, weight).ok().flatten();
        self.glyphs.insert((ch, weight), glyph);
        glyph
    }

    fn find(&mut self, ch: char, weight: u16) -> Result<Option<(usize, u16, f32)>> {
        let mut buffer = [0; 2];
        let text = ch.encode_utf16(&mut buffer).to_vec();
        let length = text.len() as u32;
        let is_hangul = matches!(ch, '\u{1100}'..='\u{11FF}' | '\u{3130}'..='\u{318F}' | '\u{AC00}'..='\u{D7A3}');
        let locale = if is_hangul { w!("ko-KR") } else { w!("ja-JP") };
        let source: IDWriteTextAnalysisSource = Source { text, locale }.into();
        let mut mapped = 0;
        let mut font = None;
        let mut scale = 1.0;
        // SAFETY: the source holds `length` UTF-16 units and the out pointers are valid.
        unsafe {
            self.fallback.MapCharacters(
                &source,
                0,
                length,
                Some(&self.collection),
                w!("Segoe UI"),
                DWRITE_FONT_WEIGHT(i32::from(weight)),
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                &mut mapped,
                &mut font,
                &mut scale,
            )?;
            let has = |font: &IDWriteFont| font.HasCharacter(u32::from(ch)).is_ok_and(|has| has.as_bool());
            let Some(font) = font.filter(has).or_else(|| self.search(ch, weight)) else { return Ok(None) };
            let face = font.CreateFontFace()?;
            let mut glyph = 0;
            face.GetGlyphIndices(&u32::from(ch), 1, &mut glyph)?;
            let mut metrics = DWRITE_FONT_METRICS::default();
            face.GetMetrics(&mut metrics);
            let em = f32::from(metrics.designUnitsPerEm);
            let mut glyph_metrics = DWRITE_GLYPH_METRICS::default();
            face.GetDesignGlyphMetrics(&glyph, 1, &mut glyph_metrics, false)?;
            let index = match self.faces.iter().position(|(known, s)| *known == face && *s == scale) {
                Some(index) => index,
                None => {
                    self.faces.push((face, scale));
                    self.faces.len() - 1
                }
            };
            Ok(Some((index, glyph, glyph_metrics.advanceWidth as f32 / em * scale)))
        }
    }

    /// Any font with the character, for systems without a rule for it.
    fn search(&self, ch: char, weight: u16) -> Option<IDWriteFont> {
        // SAFETY: plain COM calls on live objects.
        unsafe {
            (0..self.collection.GetFontFamilyCount()).find_map(|i| {
                let family = self.collection.GetFontFamily(i).ok()?;
                let weight = DWRITE_FONT_WEIGHT(i32::from(weight));
                let font =
                    family.GetFirstMatchingFont(weight, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL).ok()?;
                font.HasCharacter(u32::from(ch)).is_ok_and(|has| has.as_bool()).then_some(font)
            })
        }
    }

    pub fn outline(&self, font: usize, glyph: u16) -> Outline {
        let Some((face, scale)) = self.faces.get(font) else { return Outline::default() };
        let sink = Sink { out: RefCell::new(Vec::new()), unit: scale / OUTLINE_SIZE, is_open: Cell::new(false) };
        let sink: ID2D1SimplifiedGeometrySink = sink.into();
        // SAFETY: the single glyph index is valid for the call.
        unsafe {
            if face.GetGlyphRunOutline(OUTLINE_SIZE, &glyph, None, None, 1, false, false, &sink).is_err() {
                return Outline::default();
            }
            Outline(sink.cast_object_ref::<Sink>().map(|s| s.out.take()).unwrap_or_default())
        }
    }
}

/* ---- Text source ------------------------------------------------------------- */

#[implement(IDWriteTextAnalysisSource)]
struct Source {
    text: Vec<u16>,
    /// Decides whose shapes of the shared Han characters are taken
    locale: PCWSTR,
}

impl IDWriteTextAnalysisSource_Impl for Source_Impl {
    fn GetTextAtPosition(&self, position: u32, text: *mut *mut u16, length: *mut u32) -> Result<()> {
        let rest = self.text.get(position as usize..).unwrap_or(&[]);
        // SAFETY: DirectWrite passes valid out pointers.
        unsafe {
            *text = if rest.is_empty() { std::ptr::null_mut() } else { rest.as_ptr().cast_mut() };
            *length = rest.len() as u32;
        }
        Ok(())
    }

    fn GetTextBeforePosition(&self, position: u32, text: *mut *mut u16, length: *mut u32) -> Result<()> {
        let count = if (position as usize) <= self.text.len() { position } else { 0 };
        // SAFETY: as above
        unsafe {
            *text = if count == 0 { std::ptr::null_mut() } else { self.text.as_ptr().cast_mut() };
            *length = count;
        }
        Ok(())
    }

    fn GetParagraphReadingDirection(&self) -> DWRITE_READING_DIRECTION {
        DWRITE_READING_DIRECTION_LEFT_TO_RIGHT
    }

    fn GetLocaleName(&self, position: u32, length: *mut u32, locale: *mut *mut u16) -> Result<()> {
        // SAFETY: as above
        unsafe {
            *length = self.text.len() as u32 - position;
            *locale = self.locale.0.cast_mut();
        }
        Ok(())
    }

    fn GetNumberSubstitution(
        &self,
        position: u32,
        length: *mut u32,
        substitution: windows::core::OutRef<'_, IDWriteNumberSubstitution>,
    ) -> Result<()> {
        // SAFETY: as above
        unsafe { *length = self.text.len() as u32 - position };
        let _ = substitution.write(None);
        Ok(())
    }
}

/* ---- Outline sink --------------------------------------------------------------- */

#[implement(ID2D1SimplifiedGeometrySink)]
struct Sink {
    out: RefCell<Vec<Segment>>,
    unit: f32,
    is_open: Cell<bool>,
}

impl ID2D1SimplifiedGeometrySink_Impl for Sink_Impl {
    fn SetFillMode(&self, _: D2D1_FILL_MODE) {}

    fn SetSegmentFlags(&self, _: D2D1_PATH_SEGMENT) {}

    fn BeginFigure(&self, start: &Vector2, _: D2D1_FIGURE_BEGIN) {
        self.is_open.set(true);
        self.out.borrow_mut().push(Segment::Move(start.X * self.unit, start.Y * self.unit));
    }

    fn AddLines(&self, points: *const Vector2, count: u32) {
        // SAFETY: DirectWrite passes `count` points.
        let points = unsafe { std::slice::from_raw_parts(points, count as usize) };
        let mut out = self.out.borrow_mut();
        out.extend(points.iter().map(|p| Segment::Line(p.X * self.unit, p.Y * self.unit)));
    }

    fn AddBeziers(&self, beziers: *const D2D1_BEZIER_SEGMENT, count: u32) {
        // SAFETY: as above
        let beziers = unsafe { std::slice::from_raw_parts(beziers, count as usize) };
        let u = self.unit;
        self.out.borrow_mut().extend(beziers.iter().map(|b| {
            Segment::Cubic(
                b.point1.X * u,
                b.point1.Y * u,
                b.point2.X * u,
                b.point2.Y * u,
                b.point3.X * u,
                b.point3.Y * u,
            )
        }));
    }

    fn EndFigure(&self, _: D2D1_FIGURE_END) {
        self.is_open.set(false);
        self.out.borrow_mut().push(Segment::Close);
    }

    fn Close(&self) -> Result<()> {
        Ok(())
    }
}
