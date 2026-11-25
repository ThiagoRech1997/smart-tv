//! Primitivas de desenho da interface de TV.
//!
//! Convenção: posições e retângulos são em pixels de tela (use `pt`/`rect`/`s`
//! para converter do "espaço de design" 1920×1080). Tamanhos de fonte são em
//! unidades de design e escalados aqui dentro.

use eframe::egui::{
    self, epaint::Shadow, pos2, text::LayoutJob, vec2, Align, Align2, Color32, CornerRadius, FontData,
    FontFamily, FontId, Mesh, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2,
};
use std::sync::Arc;

pub const BASE: Color32 = Color32::from_rgb(10, 12, 17);
pub const CARD: Color32 = Color32::from_rgb(24, 29, 40);
pub const PANEL: Color32 = Color32::from_rgb(20, 25, 37);
pub const TEXT: Color32 = Color32::from_rgb(240, 242, 247);
pub const MUTED: Color32 = Color32::from_rgb(158, 166, 184);
pub const DARK_TEXT: Color32 = Color32::from_rgb(16, 18, 24);

#[derive(Clone, Copy)]
pub enum Weight {
    Regular,
    Bold,
    Light,
}

fn family(w: Weight) -> FontFamily {
    match w {
        Weight::Regular => FontFamily::Proportional,
        Weight::Bold => FontFamily::Name("bold".into()),
        Weight::Light => FontFamily::Name("light".into()),
    }
}

const REGULAR: &[&str] = &[
    "/usr/share/fonts/google-noto/NotoSans-Regular.ttf",
    "/usr/share/fonts/noto/NotoSans-Regular.ttf",
    "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
    "/usr/share/fonts/open-sans/OpenSans-Regular.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
];
const BOLD: &[&str] = &[
    "/usr/share/fonts/google-noto/NotoSans-Bold.ttf",
    "/usr/share/fonts/noto/NotoSans-Bold.ttf",
    "/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf",
    "/usr/share/fonts/open-sans/OpenSans-Bold.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
];
const LIGHT: &[&str] = &[
    "/usr/share/fonts/google-noto/NotoSans-Light.ttf",
    "/usr/share/fonts/noto/NotoSans-Light.ttf",
    "/usr/share/fonts/truetype/noto/NotoSans-Light.ttf",
    "/usr/share/fonts/open-sans/OpenSans-Light.ttf",
];

/// Usa Noto Sans do sistema se existir (fica bem mais bonito em tamanho de TV);
/// senão cai nas fontes embutidas do egui. Os emojis/ícones continuam como fallback.
pub fn install_fonts(ctx: &egui::Context) {
    let mut defs = egui::FontDefinitions::default();
    let fallback = defs.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();

    let mut load = |key: &str, candidates: &[&str]| {
        candidates.iter().find_map(|path| std::fs::read(path).ok()).map(|bytes| {
            defs.font_data.insert(key.to_owned(), Arc::new(FontData::from_owned(bytes)));
            key.to_owned()
        })
    };
    let regular = load("tv-regular", REGULAR);
    let bold = load("tv-bold", BOLD).or_else(|| regular.clone());
    let light = load("tv-light", LIGHT).or_else(|| regular.clone());

    let chain = |primary: Option<String>| primary.into_iter().chain(fallback.iter().cloned()).collect::<Vec<_>>();
    defs.families.insert(FontFamily::Proportional, chain(regular));
    defs.families.insert(FontFamily::Name("bold".into()), chain(bold));
    defs.families.insert(FontFamily::Name("light".into()), chain(light));
    ctx.set_fonts(defs);
}

pub fn cr(px: f32) -> CornerRadius {
    CornerRadius::same(px.round().clamp(0.0, 255.0) as u8)
}

pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}

pub fn lighten(c: Color32, t: f32) -> Color32 {
    lerp_color(c, Color32::WHITE, t)
}

pub fn luminance(c: Color32) -> f32 {
    (0.2126 * c.r() as f32 + 0.7152 * c.g() as f32 + 0.0722 * c.b() as f32) / 255.0
}

/// Texto legível sobre uma cor de fundo.
pub fn text_on(bg: Color32) -> Color32 {
    if luminance(bg) > 0.62 { DARK_TEXT } else { Color32::WHITE }
}

pub fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

#[derive(Clone)]
pub struct Draw {
    pub p: Painter,
    /// pixels de tela por unidade de design
    pub k: f32,
    origin: Pos2,
    /// largura/altura da tela em unidades de design (≥ 1920×1080 no formato 16:9)
    pub w: f32,
    pub h: f32,
}

impl Draw {
    pub fn new(p: Painter, rect: Rect) -> Self {
        let k = (rect.height() / 1080.0).min(rect.width() / 1920.0).max(0.25);
        Self { p, k, origin: rect.min, w: rect.width() / k, h: rect.height() / k }
    }

    pub fn clipped(&self, clip: Rect) -> Self {
        Self { p: self.p.with_clip_rect(clip), ..self.clone() }
    }

    pub fn s(&self, v: f32) -> f32 {
        v * self.k
    }
    pub fn pt(&self, x: f32, y: f32) -> Pos2 {
        pos2(self.origin.x + x * self.k, self.origin.y + y * self.k)
    }
    pub fn rect(&self, x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::from_min_size(self.pt(x, y), vec2(w, h) * self.k)
    }
    pub fn full(&self) -> Rect {
        self.rect(0.0, 0.0, self.w, self.h)
    }
    pub fn font(&self, size: f32, w: Weight) -> FontId {
        FontId::new(size * self.k, family(w))
    }

    pub fn text(&self, pos: Pos2, anchor: Align2, s: &str, size: f32, w: Weight, color: Color32) -> Rect {
        self.p.text(pos, anchor, s, self.font(size, w), color)
    }

    /// Texto com quebra de linha e "…" quando passa de `max_rows`.
    /// `pos` é o canto superior esquerdo (ou o centro do topo, se `center`).
    #[allow(clippy::too_many_arguments)]
    pub fn text_box(
        &self,
        pos: Pos2,
        s: &str,
        size: f32,
        w: Weight,
        color: Color32,
        width: f32,
        max_rows: usize,
        center: bool,
    ) -> Rect {
        let mut job = LayoutJob::simple(s.to_owned(), self.font(size, w), color, width.max(1.0));
        job.wrap.max_rows = max_rows;
        job.wrap.overflow_character = Some('…');
        if center {
            job.halign = Align::Center;
        }
        let galley = self.p.layout_job(job);
        let rect = Rect::from_min_size(pos + galley.rect.min.to_vec2(), galley.size());
        self.p.galley(pos, galley, color);
        rect
    }

    /// Uma linha, centralizada no ponto, cortada com "…" se não couber.
    pub fn text_center(&self, center: Pos2, s: &str, size: f32, w: Weight, color: Color32, width: f32) {
        let mut job = LayoutJob::simple(s.to_owned(), self.font(size, w), color, width.max(1.0));
        job.wrap.max_rows = 1;
        job.halign = Align::Center;
        let galley = self.p.layout_job(job);
        let h = galley.size().y;
        self.p.galley(pos2(center.x, center.y - h / 2.0), galley, color);
    }

    pub fn shadow(&self, r: Rect, radius: f32, blur: f32, spread: f32, offset_y: f32, color: Color32) {
        let shadow = Shadow {
            offset: [0, offset_y.round().clamp(-127.0, 127.0) as i8],
            blur: blur.round().clamp(0.0, 255.0) as u8,
            spread: spread.round().clamp(0.0, 255.0) as u8,
            color,
        };
        self.p.add(shadow.as_shape(r, cr(radius)));
    }

    pub fn focus_ring(&self, r: Rect, radius: f32, f: f32) {
        if f > 0.01 {
            self.p.rect_stroke(
                r,
                cr(radius),
                Stroke::new(self.s(4.0), Color32::WHITE.gamma_multiply(f)),
                StrokeKind::Outside,
            );
        }
    }

    /// Brilho radial suave (malha com degradê nos vértices).
    pub fn glow(&self, center: Pos2, radius: f32, color: Color32) {
        let area = Rect::from_center_size(center, Vec2::splat(radius * 2.0)).intersect(self.p.clip_rect());
        if area.width() <= 0.0 || area.height() <= 0.0 {
            return;
        }
        const N: u32 = 32;
        const M: u32 = 20;
        let mut mesh = Mesh::default();
        for j in 0..=M {
            for i in 0..=N {
                let pos = pos2(
                    area.min.x + area.width() * i as f32 / N as f32,
                    area.min.y + area.height() * j as f32 / M as f32,
                );
                let t = (1.0 - pos.distance(center) / radius).clamp(0.0, 1.0);
                mesh.colored_vertex(pos, color.gamma_multiply(t * t));
            }
        }
        for j in 0..M {
            for i in 0..N {
                let a = j * (N + 1) + i;
                let c = a + N + 1;
                mesh.add_triangle(a, a + 1, c);
                mesh.add_triangle(a + 1, c + 1, c);
            }
        }
        self.p.add(Shape::mesh(mesh));
    }

    pub fn vgradient(&self, r: Rect, top: Color32, bottom: Color32) {
        let mut mesh = Mesh::default();
        mesh.colored_vertex(r.left_top(), top);
        mesh.colored_vertex(r.right_top(), top);
        mesh.colored_vertex(r.left_bottom(), bottom);
        mesh.colored_vertex(r.right_bottom(), bottom);
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(1, 3, 2);
        self.p.add(Shape::mesh(mesh));
    }

    /// Ícone de energia (⏻) desenhado à mão, já que as fontes não têm esse glifo.
    pub fn power_icon(&self, c: Pos2, radius: f32, color: Color32) {
        let stroke = Stroke::new((radius * 0.2).max(1.5), color);
        let gap = 40f32.to_radians();
        let start = -std::f32::consts::FRAC_PI_2 + gap;
        let sweep = std::f32::consts::TAU - 2.0 * gap;
        let points: Vec<Pos2> = (0..=40)
            .map(|i| {
                let a = start + sweep * i as f32 / 40.0;
                c + vec2(a.cos(), a.sin()) * radius
            })
            .collect();
        self.p.add(Shape::line(points, stroke));
        self.p.line_segment([c - vec2(0.0, radius * 1.15), c - vec2(0.0, radius * 0.25)], stroke);
    }

    /// "Tecla + ação", ex.: [OK] Abrir. Devolve o x onde o próximo chip começa.
    pub fn chip(&self, pos: Pos2, key: &str, label: &str, alpha: f32) -> f32 {
        let galley = self.p.layout_no_wrap(key.to_owned(), self.font(20.0, Weight::Bold), DARK_TEXT);
        let pad = vec2(self.s(12.0), self.s(5.0));
        let key_rect = Rect::from_min_size(pos, galley.size() + pad * 2.0);
        self.p.rect_filled(key_rect, cr(self.s(8.0)), TEXT.gamma_multiply(alpha));
        self.p.galley(key_rect.min + pad, galley, DARK_TEXT.gamma_multiply(alpha));
        let label_rect = self.text(
            pos2(key_rect.right() + self.s(10.0), key_rect.center().y),
            Align2::LEFT_CENTER,
            label,
            22.0,
            Weight::Regular,
            MUTED.gamma_multiply(alpha),
        );
        label_rect.right() + self.s(30.0)
    }

    pub fn hints(&self, items: &[(&str, &str)]) {
        let mut x = self.pt(96.0, 0.0).x;
        let y = self.pt(0.0, self.h - 66.0).y;
        for (key, label) in items {
            x = self.chip(pos2(x, y), key, label, 1.0);
        }
    }
}
