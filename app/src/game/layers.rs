//! FULL COMBO and ALL PERFECT, whose outlined letters are rasterized once in the background.

use super::renderer::Stage;
use crate::gfx::text::Segment;
use crate::gfx::{Baseline, Canvas, Color, Family, Fonts, Paint, Rect, Style, Texture, WHITE};
use resvg::tiny_skia::{
    BlendMode, FillRule, GradientStop, LineJoin, LinearGradient, Path, PathBuilder, Pixmap, Point, Shader, SpreadMode,
    Stroke, Transform,
};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use urlate_core::rules::ease_out_quart;

const FULL_COMBO: Color = Color::rgb(0xF0C21D);
const ALL_PERFECT: [Color; 3] = [Color::rgb(0xF581FF), Color::rgb(0x77B6F4), Color::rgb(0x43DDA6)];
/// Font sizes, in thousandths of the screen height
const MAIN: (f32, f32) = (195.0, 140.0);
const OUTLINE: (f32, f32) = (250.0, 195.0);
/// Line widths at the final size, in thousandths of the screen width
const MAIN_LINE: f32 = 6.0;
const OUTLINE_LINE: f32 = 3.0;

struct Layer {
    texture: Arc<Texture>,
    font_size: f32,
}

struct Effect {
    main: Layer,
    outline: Layer,
}

#[derive(Default)]
pub struct Layers {
    size: (f32, f32),
    pending: Option<Receiver<[Effect; 2]>>,
    /// Full combo and all perfect
    effects: Option<[Effect; 2]>,
}

struct Job {
    segments: Vec<Segment>,
    text_width: f32,
    font_size: f32,
    line: f32,
    /// Height of the all perfect gradient, or None for the full combo color
    gradient: Option<f32>,
    is_filled: bool,
}

fn path(segments: &[Segment], dx: f32, dy: f32) -> Option<Path> {
    let mut path = PathBuilder::new();
    for segment in segments {
        match *segment {
            Segment::Move(x, y) => path.move_to(x + dx, y + dy),
            Segment::Line(x, y) => path.line_to(x + dx, y + dy),
            Segment::Quad(x1, y1, x, y) => path.quad_to(x1 + dx, y1 + dy, x + dx, y + dy),
            Segment::Cubic(x1, y1, x2, y2, x, y) => {
                path.cubic_to(x1 + dx, y1 + dy, x2 + dx, y2 + dy, x + dx, y + dy);
            }
            Segment::Close => path.close(),
        }
    }
    path.finish()
}

fn sk(color: Color) -> resvg::tiny_skia::Color {
    let [r, g, b, a] = color.bytes();
    resvg::tiny_skia::Color::from_rgba8(r, g, b, a)
}

fn render(job: &Job) -> Option<Layer> {
    let pad = job.line + job.font_size * 0.2;
    let (width, height) = (job.text_width + pad * 2.0, job.font_size + pad * 2.0);
    let mut pixmap = Pixmap::new(width.ceil() as u32, height.ceil() as u32)?;
    let middle = height / 2.0;
    let path = path(&job.segments, pad, middle + job.font_size * 0.294)?;

    let mut paint = resvg::tiny_skia::Paint { anti_alias: true, ..Default::default() };
    paint.shader = match job.gradient {
        None => Shader::SolidColor(sk(FULL_COMBO)),
        Some(span) => LinearGradient::new(
            Point::from_xy(0.0, middle - span / 2.0),
            Point::from_xy(0.0, middle + span / 2.0),
            vec![
                GradientStop::new(0.0, sk(ALL_PERFECT[0])),
                GradientStop::new(0.5, sk(ALL_PERFECT[1])),
                GradientStop::new(1.0, sk(ALL_PERFECT[2])),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        )?,
    };
    let stroke = Stroke { width: job.line, line_join: LineJoin::Round, ..Default::default() };
    pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    paint.shader = Shader::SolidColor(resvg::tiny_skia::Color::WHITE);
    paint.blend_mode = BlendMode::DestinationOut;
    pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
    if job.is_filled {
        paint.blend_mode = BlendMode::SourceOver;
        pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
    }
    let texture = Texture::from_premultiplied(pixmap.width(), pixmap.height(), pixmap.take());
    Some(Layer { texture: Arc::new(texture), font_size: job.font_size })
}

fn text(is_perfect: bool) -> &'static str {
    if is_perfect { "ALL PERFECT" } else { "FULL COMBO" }
}

impl Layers {
    /// Rasterize for this screen size, unless that was done before.
    pub fn prepare(&mut self, fonts: &mut Fonts, width: f32, height: f32) {
        if let Some(effects) = self.pending.as_ref().and_then(|pending| pending.try_recv().ok()) {
            self.effects = Some(effects);
            self.pending = None;
        }
        if self.size == (width, height) {
            return;
        }
        self.size = (width, height);
        let (unit, tall) = (width / 1000.0, height / 1000.0);
        let mut jobs = Vec::new();
        for is_perfect in [false, true] {
            for (sizes, line, is_filled) in [(MAIN, MAIN_LINE, true), (OUTLINE, OUTLINE_LINE, false)] {
                let font_size = (tall * sizes.0).round();
                let style = Style::new(Family::Montserrat, 800, font_size, WHITE);
                let (segments, text_width) = fonts.outline_of(text(is_perfect), &style);
                let span = if is_filled { font_size * OUTLINE.1 / MAIN.1 } else { font_size };
                jobs.push(Job {
                    segments,
                    text_width,
                    font_size,
                    line: line * unit * sizes.0 / sizes.1,
                    gradient: is_perfect.then_some(span),
                    is_filled,
                });
            }
        }
        let (sender, receiver) = channel();
        self.pending = Some(receiver);
        std::thread::spawn(move || {
            let mut layers = jobs.iter().filter_map(render);
            let mut effect = || Some(Effect { main: layers.next()?, outline: layers.next()? });
            if let (Some(full_combo), Some(all_perfect)) = (effect(), effect()) {
                let _ = sender.send([full_combo, all_perfect]);
            }
        });
    }

    pub fn draw(&self, canvas: &mut Canvas, fonts: &mut Fonts, stage: &Stage, is_perfect: bool, elapsed: f64) {
        let p = ease_out_quart((elapsed / 2000.0).clamp(0.0, 1.0)) as f32;
        let alpha = (elapsed / 200.0).min((1500.0 - elapsed) / 500.0).clamp(0.0, 1.0) as f32;
        if alpha <= 0.0 {
            return;
        }
        let (w, h) = (stage.width, stage.height);
        let tall = h / 1000.0;
        canvas.save();
        canvas.fade(alpha);

        let size = (tall * 195.0).round();
        let style = Style::new(Family::Montserrat, 800, size, WHITE).baseline(Baseline::Top);
        let shift = stage.unit * (200.0 - 150.0 * p);
        for (style, x, y) in [(style, -shift, -tall * 50.0), (style.right(), w + shift, h + tall * 50.0 - size)] {
            let around = Rect::new(0.0, y, 1.0, size);
            let paint = Paint::vertical(around, WHITE.alpha(0.2), WHITE.alpha(0.0));
            fonts.draw_painted(canvas, text(is_perfect), x, y, &style, &paint);
        }

        if let Some(effects) = &self.effects {
            let effect = &effects[usize::from(is_perfect)];
            for (layer, sizes, alpha) in [(&effect.outline, OUTLINE, 1.0 / 3.0), (&effect.main, MAIN, 1.0)] {
                let size = tall * (sizes.0 + (sizes.1 - sizes.0) * p);
                let scale = size / layer.font_size;
                let (width, height) = (layer.texture.width() as f32 * scale, layer.texture.height() as f32 * scale);
                canvas.save();
                canvas.fade(alpha);
                canvas.image(&layer.texture, Rect::centered(w / 2.0, h / 2.0, width, height));
                canvas.restore();
            }
        }
        canvas.restore();
    }
}
