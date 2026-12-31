//! Notices at the top of the screen.

use super::ease::{EASE, EASE_OUT};
use super::pointer::Ui;
use crate::gfx::{Canvas, Color, Family, Fonts, Rect, Style, WHITE};

const INK: Color = Color::rgb(0x333333);
const SOFT: Color = Color::rgb(0x6B7079);
const LIMIT: usize = 2;
const MOVE_MS: f64 = 400.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Info,
    Success,
    Warning,
    Error,
}

impl Kind {
    fn color(self) -> Color {
        Color::rgb(match self {
            Self::Info => 0x1788DE,
            Self::Success => 0x3FBF6A,
            Self::Warning => 0xF0A63A,
            Self::Error => 0xE5484D,
        })
    }
}

struct Toast {
    id: u64,
    kind: Kind,
    title: String,
    message: String,
    shown_ms: f64,
    /// None: stays until it is replaced or clicked
    life_ms: Option<f64>,
    closed_ms: Option<f64>,
}

#[derive(Default)]
pub struct Toasts {
    toasts: Vec<Toast>,
    next_id: u64,
}

impl Toasts {
    pub fn show(&mut self, now: f64, kind: Kind, title: &str, message: &str, life_ms: Option<f64>) {
        self.next_id += 1;
        self.toasts.push(Toast {
            id: self.next_id,
            kind,
            title: title.to_owned(),
            message: message.to_owned(),
            shown_ms: now,
            life_ms,
            closed_ms: None,
        });
        let open: Vec<usize> = (0..self.toasts.len()).filter(|i| self.toasts[*i].closed_ms.is_none()).collect();
        for i in open.iter().rev().skip(LIMIT) {
            self.toasts[*i].closed_ms = Some(now);
        }
    }

    /// Show a toast in place of all others.
    pub fn replace(&mut self, now: f64, kind: Kind, title: &str, message: &str, life_ms: Option<f64>) {
        self.toasts.clear();
        self.show(now, kind, title, message, life_ms);
    }

    pub fn draw(&mut self, canvas: &mut Canvas, fonts: &mut Fonts, ui: &mut Ui, size: (f32, f32)) {
        let now = ui.now;
        for toast in &mut self.toasts {
            if toast.life_ms.is_some_and(|life| now - toast.shown_ms >= life) {
                toast.closed_ms.get_or_insert(now);
            }
        }
        self.toasts.retain(|toast| toast.closed_ms.is_none_or(|at| now - at < MOVE_MS));

        let unit = (size.1 / 1080.0).max(0.75);
        let mut y = 18.0 * unit;
        for toast in self.toasts.iter_mut().rev() {
            let entering = EASE_OUT.since(now, toast.shown_ms, MOVE_MS);
            let leaving = toast.closed_ms.map_or(0.0, |at| EASE.since(now, at, MOVE_MS));
            let title = Style::new(Family::Montserrat, 700, 13.0 * unit, INK).spacing(-0.3 * unit);
            let text = Style::new(Family::Montserrat, 500, 12.5 * unit, SOFT).spacing(-0.3 * unit);
            let title_width = fonts.measure(&toast.title, &title);
            let lines = if toast.message.is_empty() {
                Vec::new()
            } else {
                fonts.wrap(&toast.message, &text, size.0 * 0.6 - title_width)
            };
            let text_width = lines.iter().map(|line| fonts.measure(line, &text)).fold(0.0, f32::max);
            let gap = if lines.is_empty() { 0.0 } else { 8.0 * unit };
            let line_height = 17.5 * unit;
            let width = (14.0 + 28.0 + 38.0) * unit + title_width + gap + text_width;
            let height = (40.0 * unit).max(lines.len() as f32 * line_height + 14.0 * unit);
            let rect = Rect::new((size.0 - width) / 2.0, y, width, height);
            let radius = (height / 2.0).min(20.0 * unit);

            canvas.save();
            canvas.fade(entering * (1.0 - leaving));
            canvas.translate(0.0, (entering - 1.0) * 50.0 * unit - leaving * 50.0 * unit);
            let cast = Rect { y: rect.y + 8.0 * unit, ..rect };
            canvas.shadow(cast, radius, 24.0 * unit, Color::rgb(0x1E283C).alpha(0.12));
            canvas.round_rect(rect, radius, WHITE);
            glyph(canvas, toast.kind, rect.x + 23.0 * unit, rect.cy(), unit);
            let x = rect.x + 42.0 * unit;
            fonts.draw(canvas, &toast.title, x, rect.cy(), &title);
            let top = rect.cy() - (lines.len() as f32 - 1.0) * line_height / 2.0;
            for (i, line) in lines.iter().enumerate() {
                fonts.draw(canvas, line, x + title_width + gap, top + i as f32 * line_height, &text);
            }
            if let Some(life) = toast.life_ms {
                let left = (1.0 - (now - toast.shown_ms) / life).clamp(0.0, 1.0) as f32;
                let bar =
                    Rect::new(rect.x + radius, rect.bottom() - 2.0 * unit, (width - radius * 2.0) * left, 2.0 * unit);
                canvas.rect(bar, toast.kind.color().alpha(0.55));
            }
            canvas.restore();
            if ui.is_clicked(rect) {
                toast.closed_ms.get_or_insert(now);
            }
            y += (height + 6.0 * unit) * entering * (1.0 - leaving);
        }
    }
}

fn glyph(canvas: &mut Canvas, kind: Kind, x: f32, y: f32, unit: f32) {
    let color = kind.color();
    let s = 18.0 / 24.0 * unit;
    let at = |px: f32, py: f32| (x + (px - 12.0) * s, y + (py - 12.0) * s);
    let width = 3.0 * s;
    match kind {
        Kind::Info => canvas.circle(x, y, 6.0 * s, color),
        Kind::Success => {
            canvas.line(at(5.0, 12.5), at(9.5, 17.0), width, true, color);
            canvas.line(at(9.5, 17.0), at(19.0, 7.5), width, true, color);
        }
        Kind::Warning => {
            canvas.line(at(12.0, 4.5), at(12.0, 14.0), width, true, color);
            canvas.circle(x, at(0.0, 19.5).1, width / 2.0, color);
        }
        Kind::Error => {
            canvas.line(at(6.5, 6.5), at(17.5, 17.5), width, true, color);
            canvas.line(at(17.5, 6.5), at(6.5, 17.5), width, true, color);
        }
    }
}
