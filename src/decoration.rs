//! Barra de título própria, com as medidas do rats-gtk-theme.
//!
//! No Wayland o GNOME não desenha a moldura das janelas: sem esta barra o winit
//! usa o `sctk-adwaita`, que imita o Adwaita com tamanhos fixos e ignora o tema
//! GTK. Aqui a barra segue `window-controls.css` do rats-gtk-theme: círculos de
//! 18 px numa área clicável de 26 px, centros a 29 px, fechar a 18 px da borda
//! direita, 14 px ao pressionar, e as cores dos papéis do rats Original v1.

use ab_glyph::{Font, FontRef, ScaleFont};
use rats_theme::Theme;
use tiny_skia::{Color, FillRule, LineCap, Paint, PathBuilder, Pixmap, Rect, Stroke, Transform};
use winit::window::{CursorIcon, ResizeDirection};

/// Quem desenha a moldura da janela.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Decorations {
    /// Barra rats no Wayland, onde o GNOME não oferece moldura do servidor;
    /// moldura do sistema nas demais plataformas (no Xorg o Mutter já usa o tema GTK).
    #[default]
    Auto,
    /// Sempre a moldura do sistema (no Wayland, a do `sctk-adwaita`).
    System,
    /// Sempre a barra rats.
    Rats,
}

/// Altura da barra em pixels lógicos, sem a linha inferior (a do headerbar GTK).
const HEIGHT: f64 = 46.0;
/// Linha inferior, `base.linha`.
const LINE: f64 = 1.0;
const DIAMETER: f64 = 18.0;
const PRESSED_DIAMETER: f64 = 14.0;
/// Área clicável: o círculo mais a borda transparente de 4 px.
const HIT: f64 = 26.0;
const SPACING: f64 = 29.0;
/// Do centro do botão fechar até a borda direita.
const RIGHT: f64 = 18.0;
/// Metade do lado dos ícones e espessura do traço.
const ICON: f64 = 3.5;
const ICON_STROKE: f64 = 1.5;
/// Corpo do título do GNOME (fonte da interface, 11 pt em negrito), medido no em.
const TITLE_POINTS: f64 = 11.0;
/// Deslocamento do negrito sintético, em pixels lógicos: a aplicação só fornece a fonte regular.
const TITLE_EMBOLDEN: f64 = 0.6;
const TITLE_PADDING: f64 = 12.0;
/// Faixa interna das bordas que redimensiona a janela.
const EDGE: f64 = 4.0;

/// Botões da barra, da direita para a esquerda no layout do GNOME.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Control {
    Minimize,
    Maximize,
    Close,
}

impl Control {
    const ALL: [Self; 3] = [Self::Close, Self::Maximize, Self::Minimize];

    /// Centro em pixels lógicos, medido a partir da borda direita.
    fn offset(self) -> f64 {
        let index = Self::ALL.iter().position(|c| *c == self).unwrap_or(0);
        RIGHT + SPACING * index as f64
    }
}

/// O que está sob o ponteiro.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hit {
    Resize(ResizeDirection),
    Control(Control),
    Bar,
    Content,
}

impl Hit {
    pub(crate) fn cursor(self) -> CursorIcon {
        match self {
            Hit::Resize(direction) => CursorIcon::from(direction),
            _ => CursorIcon::Default,
        }
    }
}

#[derive(Clone, Copy)]
struct Palette {
    background: [u8; 3],
    backdrop: [u8; 3],
    line: [u8; 3],
    title: [u8; 3],
    icon: [u8; 3],
    minimize: [u8; 3],
    minimize_hover: [u8; 3],
    maximize: [u8; 3],
    maximize_hover: [u8; 3],
    close: [u8; 3],
    close_hover: [u8; 3],
}

impl Palette {
    /// Os mesmos papéis que `window-controls.css` e `widgets.css` usam.
    fn from_theme(theme: &Theme) -> Self {
        let get = |category: &str, role: &str, fallback: [u8; 3]| match theme.role(category, role) {
            Some(ratatui::style::Color::Rgb(r, g, b)) => [r, g, b],
            _ => fallback,
        };
        Self {
            background: get("base", "superficie", [0x32, 0x2A, 0x24]),
            backdrop: get("base", "fundo", [0x28, 0x21, 0x1C]),
            line: get("base", "linha", [0x50, 0x44, 0x3A]),
            title: get("base", "texto", [0xEB, 0xDB, 0xB2]),
            icon: get("base", "escuro", [0x1D, 0x18, 0x14]),
            minimize: get("semantica", "acento", [0xD7, 0x99, 0x21]),
            minimize_hover: get("semantica", "andamento", [0xFA, 0xBD, 0x2F]),
            maximize: get("interacao", "prompt", [0x98, 0x97, 0x1A]),
            maximize_hover: get("semantica", "sucesso", [0xB8, 0xBB, 0x26]),
            close: get("matizes", "laranja", [0xCC, 0x4D, 0x22]),
            close_hover: get("semantica", "erro", [0xFB, 0x49, 0x34]),
        }
    }

    fn button(&self, control: Control, hover: bool) -> [u8; 3] {
        match (control, hover) {
            (Control::Minimize, false) => self.minimize,
            (Control::Minimize, true) => self.minimize_hover,
            (Control::Maximize, false) => self.maximize,
            (Control::Maximize, true) => self.maximize_hover,
            (Control::Close, false) => self.close,
            (Control::Close, true) => self.close_hover,
        }
    }
}

fn color([r, g, b]: [u8; 3]) -> Color {
    Color::from_rgba8(r, g, b, 255)
}

/// Imagem RGBA pronta para a GPU, com a largura da janela.
pub(crate) struct BarImage {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) rgba: Vec<u8>,
}

pub(crate) struct TitleBar<'a> {
    font: Option<FontRef<'a>>,
    title: String,
    palette: Palette,
    scale: f64,
    width: u32,
    focused: bool,
    maximized: bool,
    hover: Option<Control>,
    pressed: Option<Control>,
    dirty: bool,
}

impl<'a> TitleBar<'a> {
    pub(crate) fn new(title: &str, font: &'a [u8]) -> Self {
        Self {
            font: FontRef::try_from_slice(font).ok(),
            title: title.to_owned(),
            palette: Palette::from_theme(&Theme::original()),
            scale: 1.0,
            width: 0,
            focused: true,
            maximized: false,
            hover: None,
            pressed: None,
            dirty: true,
        }
    }

    /// Altura total em pixels físicos, linha inferior incluída.
    pub(crate) fn height(&self) -> u32 {
        ((HEIGHT + LINE) * self.scale).round() as u32
    }

    fn set<T: PartialEq>(field: &mut T, value: T, dirty: &mut bool) {
        if *field != value {
            *field = value;
            *dirty = true;
        }
    }

    pub(crate) fn set_scale(&mut self, scale: f64) {
        Self::set(&mut self.scale, scale, &mut self.dirty);
    }

    pub(crate) fn set_width(&mut self, width: u32) {
        Self::set(&mut self.width, width, &mut self.dirty);
    }

    pub(crate) fn set_title(&mut self, title: &str) {
        Self::set(&mut self.title, title.to_owned(), &mut self.dirty);
    }

    pub(crate) fn set_focused(&mut self, focused: bool) {
        Self::set(&mut self.focused, focused, &mut self.dirty);
        if !focused {
            self.set_pointer(None);
            self.pressed = None;
        }
    }

    pub(crate) fn set_maximized(&mut self, maximized: bool) {
        self.maximized = maximized;
    }

    pub(crate) fn maximized(&self) -> bool {
        self.maximized
    }

    /// Atualiza o botão sob o ponteiro; devolve se a barra precisa ser redesenhada.
    pub(crate) fn set_pointer(&mut self, hit: Option<Hit>) -> bool {
        let hover = match hit {
            Some(Hit::Control(control)) => Some(control),
            _ => None,
        };
        let before = self.dirty;
        Self::set(&mut self.hover, hover, &mut self.dirty);
        self.dirty && !before
    }

    pub(crate) fn press(&mut self, control: Control) {
        Self::set(&mut self.pressed, Some(control), &mut self.dirty);
    }

    /// Solta o botão pressionado; devolve o controle se o ponteiro ainda está sobre ele.
    pub(crate) fn release(&mut self) -> Option<Control> {
        let pressed = self.pressed.take();
        if pressed.is_some() {
            self.dirty = true;
        }
        pressed.filter(|control| self.hover == Some(*control))
    }

    pub(crate) fn pressed(&self) -> bool {
        self.pressed.is_some()
    }

    /// Classifica um ponto em pixels físicos da janela.
    pub(crate) fn hit(&self, (x, y): (f64, f64), size: (u32, u32)) -> Hit {
        let (x, y) = (x / self.scale, y / self.scale);
        let (width, height) = (
            f64::from(size.0) / self.scale,
            f64::from(size.1) / self.scale,
        );
        if !self.maximized {
            let west = x < EDGE;
            let east = x >= width - EDGE;
            let north = y < EDGE;
            let south = y >= height - EDGE;
            let direction = match (north, south, west, east) {
                (true, _, true, _) => Some(ResizeDirection::NorthWest),
                (true, _, _, true) => Some(ResizeDirection::NorthEast),
                (_, true, true, _) => Some(ResizeDirection::SouthWest),
                (_, true, _, true) => Some(ResizeDirection::SouthEast),
                (true, ..) => Some(ResizeDirection::North),
                (_, true, ..) => Some(ResizeDirection::South),
                (_, _, true, _) => Some(ResizeDirection::West),
                (_, _, _, true) => Some(ResizeDirection::East),
                _ => None,
            };
            if let Some(direction) = direction {
                return Hit::Resize(direction);
            }
        }
        if y >= HEIGHT + LINE {
            return Hit::Content;
        }
        for control in Control::ALL {
            let cx = width - control.offset();
            if (x - cx).abs() <= HIT / 2.0 && (y - HEIGHT / 2.0).abs() <= HIT / 2.0 {
                return Hit::Control(control);
            }
        }
        Hit::Bar
    }

    /// Desenha a barra se algo mudou desde o último quadro.
    pub(crate) fn render_if_dirty(&mut self) -> Option<BarImage> {
        if !self.dirty || self.width == 0 {
            return None;
        }
        self.dirty = false;
        self.render()
    }

    fn render(&self) -> Option<BarImage> {
        let (width, height) = (self.width, self.height());
        let mut pixmap = Pixmap::new(width, height)?;
        let s = self.scale as f32;
        let palette = &self.palette;
        pixmap.fill(color(if self.focused {
            palette.background
        } else {
            palette.backdrop
        }));
        let line = (LINE * self.scale).round().max(1.0) as f32;
        if let Some(rect) = Rect::from_xywh(0.0, height as f32 - line, width as f32, line) {
            pixmap.fill_rect(rect, &paint(palette.line), Transform::identity(), None);
        }
        let center_y = (HEIGHT / 2.0) as f32 * s;
        for control in Control::ALL {
            let cx = width as f32 - control.offset() as f32 * s;
            let pressed = self.pressed == Some(control) && self.hover == Some(control);
            let diameter = if pressed { PRESSED_DIAMETER } else { DIAMETER } as f32 * s;
            let fill = palette.button(control, self.hover == Some(control));
            if let Some(circle) = PathBuilder::from_circle(cx, center_y, diameter / 2.0) {
                pixmap.fill_path(
                    &circle,
                    &paint(fill),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
            self.icon(&mut pixmap, control, (cx, center_y));
        }
        let leftmost = width as f32 - (Control::Minimize.offset() + HIT / 2.0) as f32 * s;
        self.title(&mut pixmap, leftmost - TITLE_PADDING as f32 * s, center_y);
        Some(BarImage {
            width,
            height,
            // Opaca: RGBA pré-multiplicado e direto coincidem.
            rgba: pixmap.take(),
        })
    }

    fn icon(&self, pixmap: &mut Pixmap, control: Control, (cx, cy): (f32, f32)) {
        let s = self.scale as f32;
        let r = ICON as f32 * s;
        let mut path = PathBuilder::new();
        match control {
            Control::Minimize => {
                path.move_to(cx - r, cy + r * 0.6);
                path.line_to(cx + r, cy + r * 0.6);
            }
            Control::Maximize => {
                if let Some(rect) = Rect::from_ltrb(cx - r, cy - r, cx + r, cy + r) {
                    path.push_rect(rect);
                }
            }
            Control::Close => {
                path.move_to(cx - r, cy - r);
                path.line_to(cx + r, cy + r);
                path.move_to(cx + r, cy - r);
                path.line_to(cx - r, cy + r);
            }
        }
        if let Some(path) = path.finish() {
            let stroke = Stroke {
                width: ICON_STROKE as f32 * s,
                line_cap: LineCap::Round,
                ..Stroke::default()
            };
            pixmap.stroke_path(
                &path,
                &paint(self.palette.icon),
                &stroke,
                Transform::identity(),
                None,
            );
        }
    }

    /// Título centrado na janela, encurtado com reticências antes dos botões.
    fn title(&self, pixmap: &mut Pixmap, limit: f32, center_y: f32) {
        let Some(font) = &self.font else { return };
        // `as_scaled` mede a altura da caixa da fonte, que nas Nerd Fonts é bem
        // maior que o em; o tamanho em pontos usa o em, como o GTK.
        let Some(size) = font.pt_to_px_scale((TITLE_POINTS * self.scale) as f32) else {
            return;
        };
        let scaled = font.as_scaled(size);
        let padding = TITLE_PADDING as f32 * self.scale as f32;
        let available = limit - padding;
        if available <= 0.0 {
            return;
        }
        let measure = |text: &str| -> f32 {
            let mut width = 0.0;
            let mut previous = None;
            for c in text.chars() {
                let id = scaled.glyph_id(c);
                if let Some(previous) = previous {
                    width += scaled.kern(previous, id);
                }
                width += scaled.h_advance(id);
                previous = Some(id);
            }
            width
        };
        let mut text = self.title.clone();
        let mut text_width = measure(&text);
        while text_width > available && !text.is_empty() {
            text.pop();
            while text.ends_with(' ') {
                text.pop();
            }
            text_width = measure(&format!("{text}…"));
            if text_width <= available {
                text.push('…');
            }
        }
        let width = pixmap.width() as f32;
        let x = ((width - text_width) / 2.0)
            .min(limit - text_width)
            .max(padding);
        // Centra pelas maiúsculas, não pela caixa da fonte, que inclui os ícones.
        let cap = font
            .outline_glyph(scaled.scaled_glyph('H'))
            .map_or(scaled.ascent() * 0.7, |outline| {
                outline.px_bounds().height()
            });
        let baseline = (center_y + cap / 2.0).round();
        let [r, g, b] = self.palette.title;
        let (stride, rows) = (pixmap.width() as i32, pixmap.height() as i32);
        let bold = (TITLE_EMBOLDEN * self.scale) as f32;
        let mut coverage = vec![0.0f32; (stride * rows) as usize];
        let mut caret = x;
        let mut previous = None;
        for c in text.chars() {
            let id = scaled.glyph_id(c);
            if let Some(previous) = previous {
                caret += scaled.kern(previous, id);
            }
            for shift in [0.0, bold] {
                let glyph = id.with_scale_and_position(
                    scaled.scale(),
                    ab_glyph::point(caret + shift, baseline),
                );
                let Some(outline) = font.outline_glyph(glyph) else {
                    continue;
                };
                let bounds = outline.px_bounds();
                outline.draw(|gx, gy, value| {
                    let px = bounds.min.x as i32 + gx as i32;
                    let py = bounds.min.y as i32 + gy as i32;
                    if px >= 0 && py >= 0 && px < stride && py < rows {
                        let cell = &mut coverage[(py * stride + px) as usize];
                        *cell = cell.max(value.clamp(0.0, 1.0));
                    }
                });
            }
            caret += scaled.h_advance(id);
            previous = Some(id);
        }
        let data = pixmap.data_mut();
        for (pixel, a) in data.as_chunks_mut::<4>().0.iter_mut().zip(coverage) {
            if a > 0.0 {
                for (channel, value) in pixel[..3].iter_mut().zip([r, g, b]) {
                    *channel =
                        (f32::from(value) * a + f32::from(*channel) * (1.0 - a)).round() as u8;
                }
            }
        }
    }
}

fn paint(rgb: [u8; 3]) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color(color(rgb));
    paint.anti_alias = true;
    paint
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(scale: f64, width: u32) -> TitleBar<'static> {
        let mut bar = TitleBar::new("rats", &[]);
        bar.set_scale(scale);
        bar.set_width(width);
        bar
    }

    fn pixel(image: &BarImage, x: u32, y: u32) -> [u8; 3] {
        let i = ((y * image.width + x) * 4) as usize;
        [image.rgba[i], image.rgba[i + 1], image.rgba[i + 2]]
    }

    #[test]
    fn height_follows_the_gtk_header_bar() {
        assert_eq!(bar(1.0, 400).height(), 47);
        assert_eq!(bar(2.0, 400).height(), 94);
        assert_eq!(bar(1.25, 400).height(), 59);
    }

    #[test]
    fn buttons_sit_where_the_gtk_theme_puts_them() {
        let bar = bar(1.0, 400);
        let size = (400, 300);
        assert_eq!(bar.hit((382.0, 23.0), size), Hit::Control(Control::Close));
        assert_eq!(
            bar.hit((353.0, 23.0), size),
            Hit::Control(Control::Maximize)
        );
        assert_eq!(
            bar.hit((324.0, 23.0), size),
            Hit::Control(Control::Minimize)
        );
        // A área clicável tem 26 px: 13 px para cada lado do centro.
        assert_eq!(bar.hit((369.0, 23.0), size), Hit::Control(Control::Close));
        assert_eq!(bar.hit((200.0, 23.0), size), Hit::Bar);
        assert_eq!(bar.hit((200.0, 47.0), size), Hit::Content);
    }

    #[test]
    fn edges_resize_unless_maximized() {
        let mut bar = bar(1.0, 400);
        let size = (400, 300);
        assert_eq!(
            bar.hit((1.0, 1.0), size),
            Hit::Resize(ResizeDirection::NorthWest)
        );
        assert_eq!(
            bar.hit((399.0, 150.0), size),
            Hit::Resize(ResizeDirection::East)
        );
        assert_eq!(
            bar.hit((200.0, 299.0), size),
            Hit::Resize(ResizeDirection::South)
        );
        bar.set_maximized(true);
        assert_eq!(bar.hit((1.0, 1.0), size), Hit::Bar);
        assert_eq!(bar.hit((399.0, 150.0), size), Hit::Content);
    }

    #[test]
    fn hit_areas_scale_with_the_window() {
        let bar = bar(2.0, 800);
        assert_eq!(
            bar.hit((764.0, 46.0), (800, 600)),
            Hit::Control(Control::Close)
        );
    }

    #[test]
    fn renders_18px_circles_in_theme_colors() {
        let mut bar = bar(1.0, 400);
        let image = bar.render_if_dirty().expect("barra desenhada");
        assert_eq!((image.width, image.height), (400, 47));
        let palette = Palette::from_theme(&Theme::original());
        assert_eq!(pixel(&image, 200, 10), palette.background);
        assert_eq!(pixel(&image, 200, 46), palette.line);
        // Dentro do círculo, longe do ícone.
        assert_eq!(pixel(&image, 382, 16), palette.close);
        assert_eq!(pixel(&image, 353, 16), palette.maximize);
        assert_eq!(pixel(&image, 324, 16), palette.minimize);
        // 18 px de diâmetro: 10 px acima do centro já é fundo.
        assert_eq!(pixel(&image, 382, 13), palette.background);
        assert!(bar.render_if_dirty().is_none(), "nada mudou");
    }

    #[test]
    fn hover_and_press_change_the_button() {
        let mut bar = bar(1.0, 400);
        bar.render_if_dirty();
        let palette = Palette::from_theme(&Theme::original());
        assert!(bar.set_pointer(Some(Hit::Control(Control::Close))));
        let image = bar.render_if_dirty().unwrap();
        assert_eq!(pixel(&image, 382, 16), palette.close_hover);
        bar.press(Control::Close);
        let image = bar.render_if_dirty().unwrap();
        // Pressionado, o círculo encolhe para 14 px.
        assert_eq!(pixel(&image, 382, 15), palette.background);
        assert_eq!(bar.release(), Some(Control::Close));
        bar.press(Control::Close);
        bar.set_pointer(Some(Hit::Bar));
        assert_eq!(bar.release(), None, "soltar fora do botão não age");
    }

    #[test]
    fn backdrop_uses_the_window_background() {
        let mut bar = bar(1.0, 400);
        bar.set_focused(false);
        let image = bar.render_if_dirty().unwrap();
        let palette = Palette::from_theme(&Theme::original());
        assert_eq!(pixel(&image, 200, 10), palette.backdrop);
    }
}
