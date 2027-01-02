//! Records shapes as instances and batches them by texture and clip.

use super::color::{Color, WHITE};
use super::texture::Texture;
use bytemuck::{Pod, Zeroable};
use std::collections::HashMap;
use std::f32::consts::PI;
use std::sync::Arc;

pub const RAMP_WIDTH: usize = 256;
pub const RAMP_ROWS: usize = 256;

const RECT: u32 = 0;
const RECT_STROKE: u32 = 1;
const ARC: u32 = 2;
const PIE: u32 = 3;
const LINE: u32 = 4;
const TRIANGLE: u32 = 5;
const GLYPH: u32 = 6;
const IMAGE: u32 = 7;
const SHADOW: u32 = 8;
const BULLET: u32 = 9;
const FLICK: u32 = 10;
const FLICK_OUTLINE: u32 = 11;
const TRAIL: u32 = 12;
const CHEVRON: u32 = 13;
const GLOW_RING: u32 = 14;
const FROST: u32 = 15;

/// Mask that keeps everything
const OPEN_MASK: [f32; 4] = [-1e5, -1e5, 1e5, 1e5];

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct Instance {
    pub basis: [f32; 4],
    pub origin: [f32; 4],
    pub bounds: [f32; 4],
    pub p0: [f32; 4],
    pub p1: [f32; 4],
    pub axis: [f32; 4],
    pub color0: [f32; 4],
    pub color1: [f32; 4],
    pub mode: [u32; 4],
    pub mask: [f32; 4],
    pub tilt: [f32; 4],
}

impl Instance {
    /// The whole of an image on `rect`.
    pub fn image(rect: Rect) -> Self {
        let bounds = [rect.x, rect.y, rect.right(), rect.bottom()];
        Self {
            basis: [1.0, 0.0, 0.0, 1.0],
            origin: [0.0, 0.0, 1.0, 0.0],
            bounds,
            p0: bounds,
            p1: [0.0, 0.0, 1.0, 1.0],
            axis: [0.0; 4],
            color0: [1.0; 4],
            color1: [1.0; 4],
            mode: [IMAGE, 0, 0, 0],
            mask: OPEN_MASK,
            tilt: [0.0; 4],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn centered(cx: f32, cy: f32, w: f32, h: f32) -> Self {
        Self { x: cx - w / 2.0, y: cy - h / 2.0, w, h }
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    pub fn cx(&self) -> f32 {
        self.x + self.w / 2.0
    }

    pub fn cy(&self) -> f32 {
        self.y + self.h / 2.0
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }

    pub fn inset(&self, dx: f32, dy: f32) -> Self {
        Self { x: self.x + dx, y: self.y + dy, w: self.w - dx * 2.0, h: self.h - dy * 2.0 }
    }

    pub fn intersect(&self, other: &Self) -> Self {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        Self {
            x,
            y,
            w: (self.right().min(other.right()) - x).max(0.0),
            h: (self.bottom().min(other.bottom()) - y).max(0.0),
        }
    }
}

/// x' = a·x + c·y + e, y' = b·x + d·y + f
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform {
    pub a: f32,
    pub b: f32,
    pub c: f32,
    pub d: f32,
    pub e: f32,
    pub f: f32,
}

impl Transform {
    pub const IDENTITY: Self = Self { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 };

    fn then(self, inner: Self) -> Self {
        Self {
            a: self.a * inner.a + self.c * inner.b,
            b: self.b * inner.a + self.d * inner.b,
            c: self.a * inner.c + self.c * inner.d,
            d: self.b * inner.c + self.d * inner.d,
            e: self.a * inner.e + self.c * inner.f + self.e,
            f: self.b * inner.e + self.d * inner.f + self.f,
        }
    }

    pub fn scale_factor(&self) -> f32 {
        (self.a * self.d - self.b * self.c).abs().sqrt()
    }

    pub fn is_translation(&self) -> bool {
        self.a == 1.0 && self.b == 0.0 && self.c == 0.0 && self.d == 1.0
    }

    pub fn apply(&self, x: f32, y: f32) -> (f32, f32) {
        (self.a * x + self.c * y + self.e, self.b * x + self.d * y + self.f)
    }
}

/// Color stops from 0 to 1.
pub type Stops = Vec<(f32, Color)>;

#[derive(Debug, Clone)]
pub enum Paint {
    Solid(Color),
    /// From (x0, y0) to (x1, y1)
    Linear([f32; 4], Stops),
    /// Around (x, y) with a radius
    Radial([f32; 3], Stops),
}

impl From<Color> for Paint {
    fn from(color: Color) -> Self {
        Self::Solid(color)
    }
}

impl Paint {
    pub fn horizontal(rect: Rect, from: Color, to: Color) -> Self {
        Self::Linear([rect.x, 0.0, rect.right(), 0.0], vec![(0.0, from), (1.0, to)])
    }

    pub fn vertical(rect: Rect, from: Color, to: Color) -> Self {
        Self::Linear([0.0, rect.y, 0.0, rect.bottom()], vec![(0.0, from), (1.0, to)])
    }
}

#[derive(Debug, Clone)]
pub struct Batch {
    pub texture: Option<Arc<Texture>>,
    pub clip: Option<Rect>,
    /// Shows what was drawn before it
    pub is_frost: bool,
    pub start: u32,
    pub count: u32,
}

#[derive(Debug, Clone, Copy)]
struct State {
    transform: Transform,
    alpha: f32,
    clip: Option<Rect>,
    /// Corners and radius
    mask: ([f32; 4], f32),
    tilt: [f32; 4],
    additive: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            transform: Transform::IDENTITY,
            alpha: 1.0,
            clip: None,
            mask: (OPEN_MASK, 0.0),
            tilt: [0.0; 4],
            additive: false,
        }
    }
}

struct Brush {
    kind: u32,
    row: u32,
    axis: [f32; 4],
    color0: Color,
    color1: Color,
}

pub struct Canvas {
    pub instances: Vec<Instance>,
    pub batches: Vec<Batch>,
    pub ramps: Vec<[u8; 4]>,
    pub ramps_dirty: bool,
    ramp_rows: HashMap<Vec<u32>, u32>,
    state: State,
    stack: Vec<State>,
}

impl Default for Canvas {
    fn default() -> Self {
        Self {
            instances: Vec::with_capacity(4096),
            batches: Vec::with_capacity(64),
            ramps: vec![[0; 4]; RAMP_WIDTH * RAMP_ROWS],
            ramps_dirty: true,
            ramp_rows: HashMap::new(),
            state: State::default(),
            stack: Vec::new(),
        }
    }
}

impl Canvas {
    pub fn begin(&mut self) {
        self.instances.clear();
        self.batches.clear();
        self.stack.clear();
        self.state = State::default();
        if self.ramp_rows.len() > RAMP_ROWS * 3 / 4 {
            self.ramp_rows.clear();
        }
    }

    /* ---- State ------------------------------------------------------------- */

    pub fn save(&mut self) {
        self.stack.push(self.state);
    }

    pub fn restore(&mut self) {
        if let Some(state) = self.stack.pop() {
            self.state = state;
        }
    }

    pub fn translate(&mut self, x: f32, y: f32) {
        self.transform(Transform { e: x, f: y, ..Transform::IDENTITY });
    }

    pub fn scale(&mut self, x: f32, y: f32) {
        self.transform(Transform { a: x, d: y, ..Transform::IDENTITY });
    }

    pub fn scale_about(&mut self, cx: f32, cy: f32, scale: f32) {
        self.translate(cx, cy);
        self.scale(scale, scale);
        self.translate(-cx, -cy);
    }

    pub fn rotate(&mut self, angle: f32) {
        let (sin, cos) = angle.sin_cos();
        self.transform(Transform { a: cos, b: sin, c: -sin, d: cos, e: 0.0, f: 0.0 });
    }

    fn transform(&mut self, inner: Transform) {
        self.state.transform = self.state.transform.then(inner);
    }

    pub fn current_transform(&self) -> Transform {
        self.state.transform
    }

    /// Multiply the opacity of everything drawn until the matching `restore`.
    pub fn fade(&mut self, alpha: f32) {
        self.state.alpha *= alpha.clamp(0.0, 1.0);
    }

    pub fn alpha(&self) -> f32 {
        self.state.alpha
    }

    /// Add colors instead of covering what is below.
    pub fn set_additive(&mut self, additive: bool) {
        self.state.additive = additive;
    }

    /// Limit drawing to a rectangle of the current, unrotated space.
    pub fn clip(&mut self, rect: Rect) {
        let (x0, y0) = self.state.transform.apply(rect.x, rect.y);
        let (x1, y1) = self.state.transform.apply(rect.right(), rect.bottom());
        let screen = Rect::new(x0.min(x1), y0.min(y1), (x1 - x0).abs(), (y1 - y0).abs());
        self.state.clip = Some(self.state.clip.map_or(screen, |clip| clip.intersect(&screen)));
    }

    /// Keep only what is inside a rounded rectangle of the current, unrotated space.
    pub fn mask(&mut self, rect: Rect, radius: f32) {
        let t = self.state.transform;
        let (x0, y0) = t.apply(rect.x, rect.y);
        let (x1, y1) = t.apply(rect.right(), rect.bottom());
        self.state.mask = ([x0, y0, x1, y1], radius * t.scale_factor());
    }

    /// Turn what is drawn in depth around a point, like `rotateX(pitch) rotateY(yaw)` in a perspective.
    pub fn tilt(&mut self, cx: f32, cy: f32, pitch: f32, yaw: f32) {
        let (x, y) = self.state.transform.apply(cx, cy);
        self.state.tilt = [x, y, pitch, yaw];
    }

    /* ---- Paint -------------------------------------------------------------- */

    fn ramp_row(&mut self, stops: &Stops) -> u32 {
        let key: Vec<u32> =
            stops.iter().flat_map(|(at, color)| [(at * 65535.0) as u32, u32::from_le_bytes(color.bytes())]).collect();
        if let Some(row) = self.ramp_rows.get(&key) {
            return *row;
        }
        let row = self.ramp_rows.len().min(RAMP_ROWS - 1);
        for (i, texel) in self.ramps[row * RAMP_WIDTH..][..RAMP_WIDTH].iter_mut().enumerate() {
            *texel = color_at(stops, i as f32 / (RAMP_WIDTH - 1) as f32).bytes();
        }
        self.ramp_rows.insert(key, row as u32);
        self.ramps_dirty = true;
        row as u32
    }

    fn brush(&mut self, paint: &Paint) -> Brush {
        let (kind, axis, stops) = match paint {
            Paint::Solid(color) => {
                return Brush { kind: 0, row: 0, axis: [0.0; 4], color0: *color, color1: *color };
            }
            Paint::Linear(axis, stops) => (1, *axis, stops),
            Paint::Radial([x, y, r], stops) => (3, [*x, *y, *r, 0.0], stops),
        };
        if let [(from, a), (to, b)] = stops[..]
            && from == 0.0
            && to == 1.0
        {
            return Brush { kind, row: 0, axis, color0: a, color1: b };
        }
        let row = self.ramp_row(stops);
        Brush { kind: kind + 1, row, axis, color0: WHITE, color1: WHITE }
    }

    /* ---- Shapes -------------------------------------------------------------- */

    fn push(&mut self, shape: u32, bounds: [f32; 4], p0: [f32; 4], p1: [f32; 4], paint: &Paint) {
        let brush = self.brush(paint);
        self.push_brush(shape, bounds, p0, p1, &brush, None);
    }

    fn push_brush(
        &mut self,
        shape: u32,
        bounds: [f32; 4],
        p0: [f32; 4],
        p1: [f32; 4],
        brush: &Brush,
        texture: Option<&Arc<Texture>>,
    ) {
        let State { transform: t, alpha, clip, mask, tilt, additive } = self.state;
        if alpha <= 0.0 || clip.is_some_and(|c| c.w <= 0.0 || c.h <= 0.0) {
            return;
        }
        let scale = t.scale_factor();
        if scale <= 0.0 {
            return;
        }
        let pad = if shape == GLYPH { 0.0 } else { 1.0 / scale };
        self.instances.push(Instance {
            basis: [t.a, t.b, t.c, t.d],
            origin: [t.e, t.f, alpha, mask.1],
            bounds: [bounds[0] - pad, bounds[1] - pad, bounds[2] + pad, bounds[3] + pad],
            p0,
            p1,
            axis: brush.axis,
            color0: brush.color0.array(),
            color1: brush.color1.array(),
            mode: [shape, brush.kind, brush.row, u32::from(additive)],
            mask: mask.0,
            tilt,
        });
        let same = |batch: &Batch| {
            batch.clip == clip
                && !batch.is_frost
                && shape != FROST
                && match (&batch.texture, texture) {
                    (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                    (_, None) => true,
                    (None, Some(_)) => true,
                }
        };
        match self.batches.last_mut() {
            Some(batch) if same(batch) => {
                batch.count += 1;
                if batch.texture.is_none() {
                    batch.texture = texture.cloned();
                }
            }
            _ => self.batches.push(Batch {
                texture: texture.cloned(),
                clip,
                is_frost: shape == FROST,
                start: self.instances.len() as u32 - 1,
                count: 1,
            }),
        }
    }

    pub fn rect(&mut self, rect: Rect, paint: impl Into<Paint>) {
        self.round_rect(rect, 0.0, paint);
    }

    pub fn round_rect(&mut self, rect: Rect, radius: f32, paint: impl Into<Paint>) {
        let half = [rect.w / 2.0, rect.h / 2.0];
        let radius = radius.min(half[0]).min(half[1]);
        self.push(
            RECT,
            [rect.x, rect.y, rect.right(), rect.bottom()],
            [rect.cx(), rect.cy(), half[0], half[1]],
            [radius, 0.0, 0.0, 0.0],
            &paint.into(),
        );
    }

    /// Outline centered on the edge of the rectangle.
    pub fn stroke_round_rect(&mut self, rect: Rect, radius: f32, width: f32, paint: impl Into<Paint>) {
        let half = [rect.w / 2.0, rect.h / 2.0];
        let radius = radius.min(half[0]).min(half[1]);
        let pad = width / 2.0;
        self.push(
            RECT_STROKE,
            [rect.x - pad, rect.y - pad, rect.right() + pad, rect.bottom() + pad],
            [rect.cx(), rect.cy(), half[0], half[1]],
            [radius, pad, 0.0, 0.0],
            &paint.into(),
        );
    }

    /// Outline drawn inside the rectangle, like a CSS border.
    pub fn border(&mut self, rect: Rect, radius: f32, width: f32, paint: impl Into<Paint>) {
        let half = width / 2.0;
        self.stroke_round_rect(rect.inset(half, half), (radius - half).max(0.0), width, paint);
    }

    pub fn circle(&mut self, x: f32, y: f32, radius: f32, paint: impl Into<Paint>) {
        self.round_rect(Rect::new(x - radius, y - radius, radius * 2.0, radius * 2.0), radius, paint);
    }

    pub fn ring(&mut self, x: f32, y: f32, radius: f32, width: f32, paint: impl Into<Paint>) {
        self.arc(x, y, radius, width, 0.0, PI * 2.0, paint);
    }

    /// Angles are in radians, clockwise from the right.
    #[allow(clippy::too_many_arguments)]
    pub fn arc(&mut self, x: f32, y: f32, radius: f32, width: f32, start: f32, sweep: f32, paint: impl Into<Paint>) {
        if sweep <= 0.0 || width <= 0.0 {
            return;
        }
        let reach = radius + width / 2.0;
        self.push(
            ARC,
            [x - reach, y - reach, x + reach, y + reach],
            [x, y, radius, width / 2.0],
            [start, sweep, 0.0, 0.0],
            &paint.into(),
        );
    }

    pub fn pie(&mut self, x: f32, y: f32, radius: f32, start: f32, sweep: f32, paint: impl Into<Paint>) {
        if sweep <= 0.0 {
            return;
        }
        self.push(
            PIE,
            [x - radius, y - radius, x + radius, y + radius],
            [x, y, radius, 0.0],
            [start, sweep, 0.0, 0.0],
            &paint.into(),
        );
    }

    pub fn line(&mut self, from: (f32, f32), to: (f32, f32), width: f32, round: bool, paint: impl Into<Paint>) {
        let pad = width / 2.0;
        self.push(
            LINE,
            [from.0.min(to.0) - pad, from.1.min(to.1) - pad, from.0.max(to.0) + pad, from.1.max(to.1) + pad],
            [from.0, from.1, to.0, to.1],
            [pad, f32::from(u8::from(round)), 0.0, 0.0],
            &paint.into(),
        );
    }

    pub fn triangle(&mut self, a: (f32, f32), b: (f32, f32), c: (f32, f32), paint: impl Into<Paint>) {
        self.push(
            TRIANGLE,
            [a.0.min(b.0).min(c.0), a.1.min(b.1).min(c.1), a.0.max(b.0).max(c.0), a.1.max(b.1).max(c.1)],
            [a.0, a.1, b.0, b.1],
            [c.0, c.1, 0.0, 0.0],
            &paint.into(),
        );
    }

    /// Round-ended "^" with its tip at the origin.
    pub fn chevron(&mut self, half: f32, depth: f32, width: f32, paint: impl Into<Paint>) {
        let pad = width / 2.0;
        self.push(
            CHEVRON,
            [-half - pad, -pad, half + pad, depth + pad],
            [-half, depth, 0.0, 0.0],
            [half, depth, pad, 0.0],
            &paint.into(),
        );
    }

    /// Shadow of a ring around the origin. `blur` is a CSS blur radius.
    pub fn glow_ring(&mut self, radius: f32, width: f32, blur: f32, color: Color) {
        let reach = radius + width / 2.0 + blur * 1.5;
        self.push(
            GLOW_RING,
            [-reach, -reach, reach, reach],
            [radius, width / 2.0, (blur / 2.0).max(0.01), 0.0],
            [0.0; 4],
            &Paint::Solid(color),
        );
    }

    /// Soft copy of a rounded rectangle. `blur` is a CSS blur radius.
    pub fn shadow(&mut self, rect: Rect, radius: f32, blur: f32, color: Color) {
        let half = [rect.w / 2.0, rect.h / 2.0];
        let radius = radius.max(blur / 2.0).min(half[0]).min(half[1]);
        self.push(
            SHADOW,
            [rect.x - blur * 1.5, rect.y - blur * 1.5, rect.right() + blur * 1.5, rect.bottom() + blur * 1.5],
            [rect.cx(), rect.cy(), half[0], half[1]],
            [radius, (blur / 2.0).max(0.01), 0.0, 0.0],
            &Paint::Solid(color),
        );
    }

    /// Bullet around the origin, pointing right. A stroke of 0 fills it.
    pub fn bullet(&mut self, width: f32, stroke: f32, paint: impl Into<Paint>) {
        let pad = stroke * 1.2;
        self.push(
            BULLET,
            [-width - pad, -width - pad, width * 2.0 + pad, width + pad],
            [width, stroke / 2.0, 0.0, 0.0],
            [0.0; 4],
            &paint.into(),
        );
    }

    /// Flick note around the origin, pointing up. A stroke of 0 fills it.
    pub fn flick(&mut self, width: f32, stroke: f32, paint: impl Into<Paint>) {
        let pad = stroke;
        self.push(
            FLICK,
            [-width - pad, -width * 1.5 - pad, width + pad, width + pad],
            [width, stroke / 2.0, 0.0, 0.0],
            [0.0; 4],
            &paint.into(),
        );
    }

    /// Outline of a flick note drawn up to a point: right edge, arc and left edge, each from 0 to 1.
    pub fn flick_outline(&mut self, width: f32, stroke: f32, stages: [f32; 3], paint: impl Into<Paint>) {
        let pad = stroke;
        self.push(
            FLICK_OUTLINE,
            [-width - pad, -width * 1.5 - pad, width + pad, width + pad],
            [width, stroke / 2.0, 0.0, 0.0],
            [stages[0], stages[1], stages[2], 0.0],
            &paint.into(),
        );
    }

    /// Comet tail along a circle that ends at `start + sweep`.
    #[allow(clippy::too_many_arguments)]
    pub fn trail(&mut self, x: f32, y: f32, radius: f32, width: f32, start: f32, sweep: f32, colors: [Color; 2]) {
        let reach = radius + width / 2.0;
        let brush = Brush { kind: 0, row: 0, axis: [0.0; 4], color0: colors[0], color1: colors[1] };
        self.push_brush(
            TRAIL,
            [x - reach, y - reach, x + reach, y + reach],
            [x, y, radius, width / 2.0],
            [start, sweep, 0.0, 0.0],
            &brush,
            None,
        );
    }

    /// Blur what was drawn so far inside `rect` and lay a color over it, like `backdrop-filter`.
    pub fn frost(&mut self, rect: Rect, radius: f32, blur: f32, tint: Color) {
        let brush = Brush { kind: 0, row: 0, axis: [0.0; 4], color0: tint, color1: tint };
        self.push_brush(
            FROST,
            [rect.x, rect.y, rect.right(), rect.bottom()],
            [rect.cx(), rect.cy(), rect.w / 2.0, rect.h / 2.0],
            [radius.min(rect.w / 2.0).min(rect.h / 2.0), blur, 0.0, 0.0],
            &brush,
            None,
        );
    }

    pub fn image(&mut self, texture: &Arc<Texture>, rect: Rect) {
        self.image_with(texture, rect, [0.0, 0.0, 1.0, 1.0], 0.0, WHITE);
    }

    /// Fill `rect` with the middle of the image, like `object-fit: cover`.
    pub fn image_cover(&mut self, texture: &Arc<Texture>, rect: Rect, radius: f32, tint: Color) {
        let (w, h) = (texture.width() as f32, texture.height() as f32);
        let scale = (rect.w / w).max(rect.h / h);
        let (u, v) = (rect.w / (w * scale) / 2.0, rect.h / (h * scale) / 2.0);
        self.image_with(texture, rect, [0.5 - u, 0.5 - v, 0.5 + u, 0.5 + v], radius, tint);
    }

    pub fn image_with(&mut self, texture: &Arc<Texture>, rect: Rect, uv: [f32; 4], radius: f32, tint: Color) {
        self.image_turned(texture, rect, uv, radius, tint, 0.0);
    }

    /// Image with its hue rotated by an angle in radians.
    pub fn image_turned(
        &mut self,
        texture: &Arc<Texture>,
        rect: Rect,
        uv: [f32; 4],
        radius: f32,
        tint: Color,
        hue: f32,
    ) {
        let bounds = [rect.x, rect.y, rect.right(), rect.bottom()];
        let axis = [radius.min(rect.w / 2.0).min(rect.h / 2.0), hue, 0.0, 0.0];
        let brush = Brush { kind: 0, row: 0, axis, color0: tint, color1: tint };
        self.push_brush(IMAGE, bounds, bounds, uv, &brush, Some(texture));
    }

    pub(super) fn glyphs(&mut self, quads: &[([f32; 4], [f32; 4])], paint: &Paint) {
        let brush = self.brush(paint);
        for (rect, uv) in quads {
            self.push_brush(GLYPH, *rect, *rect, *uv, &brush, None);
        }
    }
}

fn color_at(stops: &Stops, t: f32) -> Color {
    let next = stops.partition_point(|(at, _)| *at <= t);
    match (next.checked_sub(1).map(|i| stops[i]), stops.get(next)) {
        (Some((from, a)), Some((to, b))) => a.mix(*b, (t - from) / (to - from).max(1e-6)),
        (Some((_, a)), None) => a,
        (None, Some((_, b))) => *b,
        (None, None) => WHITE,
    }
}
