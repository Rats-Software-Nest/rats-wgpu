//! Janela nativa winit com renderização de células Ratatui via wgpu.
//!
//! Além da grade, o backend compõe as camadas RGBA devolvidas por
//! [`rats_runtime::View::raster_layers`] (imagens, fórmulas e diagramas
//! rasterizados pela aplicação), com filtro linear, transparência e recorte.
//! O tamanho da célula em pixels chega à aplicação por
//! [`rats_runtime::View::pixel_metrics_changed`] ao abrir a janela e a cada
//! mudança de escala.
//!
//! No Wayland a janela desenha a própria barra de título com as medidas e as
//! cores do rats-gtk-theme (veja [`Decorations`]), em vez da barra do
//! `sctk-adwaita`, que não segue o tema GTK.

mod decoration;
mod present;

pub use decoration::Decorations;
use decoration::{Control, Hit, TitleBar};
use present::Present;
use ratatui::{Terminal, backend::Backend};
use ratatui_wgpu::{Builder, Dimensions, Font, Viewport, WgpuBackend};
use rats_core::Error;
use rats_input::{Button, Chord, Event, Key, KeyState, Modifiers, Mouse};
use rats_runtime::{PixelMetrics, Runtime, View};
use std::{
    io,
    num::NonZeroU32,
    sync::Arc,
    time::{Duration, Instant},
};
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalPosition},
    event::{ElementState, Ime, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::{Key as WindowKey, NamedKey},
    window::{CursorIcon, Window, WindowId},
};

/// Intervalo do clique duplo na barra, o padrão do GTK.
const DOUBLE_CLICK: Duration = Duration::from_millis(400);

/// Configuração inicial. Use bytes da Monaspice Xe Nerd Font Mono instalada pela aplicação.
pub struct Options<'a> {
    pub title: &'a str,
    pub font: &'a [u8],
    pub logical_font_height: NonZeroU32,
    /// Moldura da janela; [`Decorations::Auto`] usa a barra rats no Wayland.
    pub decorations: Decorations,
}

struct Driver<'a, A: View<M>, M> {
    runtime: Runtime<A, M>,
    options: Options<'a>,
    window: Option<Arc<Window>>,
    terminal: Option<Terminal<WgpuBackend<'a, 'static, Present>>>,
    error: Option<Error>,
    cell: (u32, u32),
    modifiers: Modifiers,
    pointer: Option<PhysicalPosition<f64>>,
    pressed: Vec<Button>,
    bar: Option<TitleBar<'a>>,
    cursor: CursorIcon,
    last_bar_click: Option<Instant>,
}

impl<'a, A: View<M>, M> Driver<'a, A, M> {
    fn build(&mut self) -> Result<(), Error> {
        let window = self.window.as_ref().expect("janela criada").clone();
        let font = Font::new(self.options.font)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "fonte inválida"))?;
        let face = ttf_parser::Face::parse(self.options.font, 0)?;
        let height = (f64::from(self.options.logical_font_height.get()) * window.scale_factor())
            .round()
            .clamp(1.0, 512.0) as u32;
        let advance = face
            .glyph_index('m')
            .and_then(|glyph| face.glyph_hor_advance(glyph))
            .unwrap_or(0);
        let width = (f32::from(advance) * (height as f32 / f32::from(face.height()))) as u32;
        if width == 0 || face.height() <= 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "fonte sem métricas de célula utilizáveis",
            )
            .into());
        }
        self.cell = (width, height);
        window.set_ime_allowed(true);
        self.runtime.set_pixel_metrics(PixelMetrics {
            cell_width: width,
            cell_height: height,
            scale_factor: window.scale_factor(),
        });
        let size = window.inner_size();
        let offset = if let Some(bar) = &mut self.bar {
            bar.set_scale(window.scale_factor());
            bar.set_width(size.width);
            bar.height()
        } else {
            0
        };
        self.terminal = None;
        let mut backend = pollster::block_on(
            Builder::<Present>::from_font(font)
                .with_font_size_px(height)
                .with_viewport(Viewport::Shrink {
                    width: 0,
                    height: offset,
                })
                .with_dimensions(Dimensions {
                    width: NonZeroU32::new(size.width.max(width)).unwrap(),
                    height: NonZeroU32::new(size.height.max(offset + height)).unwrap(),
                })
                .build_with_target(window),
        )?;
        backend.post_processor_mut().set_offset(offset);
        self.terminal = Some(Terminal::new(backend)?);
        self.resized()
    }

    fn input(&mut self, event: Event) {
        self.runtime.dispatch(rats_runtime::Event::Input(event));
    }

    fn resized(&mut self) -> Result<(), Error> {
        if let Some(terminal) = &self.terminal {
            let size = terminal.backend().size()?;
            self.runtime.invalidate();
            self.input(Event::Resize {
                columns: size.width,
                rows: size.height,
            });
        }
        Ok(())
    }

    fn offset(&self) -> u32 {
        self.bar.as_ref().map_or(0, TitleBar::height)
    }

    /// Where the pointer is, as far as the title bar is concerned.
    fn bar_hit(&self) -> Option<Hit> {
        let (bar, window, pointer) = (self.bar.as_ref()?, self.window.as_ref()?, self.pointer?);
        let size = window.inner_size();
        Some(bar.hit((pointer.x, pointer.y), (size.width, size.height)))
    }

    fn set_cursor(&mut self, cursor: CursorIcon) {
        if self.cursor != cursor
            && let Some(window) = &self.window
        {
            window.set_cursor(cursor);
            self.cursor = cursor;
        }
    }

    fn redraw_bar(&self) {
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    /// Handles the pointer over the title bar and the resize edges. Returns
    /// false when the event belongs to the cells.
    fn bar_pointer(&mut self, button: Option<(MouseButton, ElementState)>) -> bool {
        // A drag that started in the cells stays there until released.
        if !self.pressed.is_empty() {
            return false;
        }
        let Some(hit) = self.bar_hit() else {
            return false;
        };
        let (Some(bar), Some(window)) = (self.bar.as_mut(), self.window.clone()) else {
            return false;
        };
        let changed = bar.set_pointer(Some(hit));
        let captured = bar.pressed();
        if changed {
            window.request_redraw();
        }
        self.set_cursor(hit.cursor());
        let in_bar = captured || hit != Hit::Content;
        let Some((button, state)) = button else {
            return in_bar;
        };
        let bar = self.bar.as_mut().expect("barra presente");
        match (button, state, hit) {
            (MouseButton::Left, ElementState::Released, _) if bar.pressed() => {
                let control = bar.release();
                window.request_redraw();
                match control {
                    Some(Control::Close) => {
                        self.input(Event::Close);
                        self.runtime.stop();
                    }
                    Some(Control::Maximize) => window.set_maximized(!bar.maximized()),
                    Some(Control::Minimize) => window.set_minimized(true),
                    None => {}
                }
                return true;
            }
            (_, _, Hit::Content) => return false,
            (MouseButton::Left, ElementState::Pressed, Hit::Resize(direction)) => {
                let _ = window.drag_resize_window(direction);
            }
            (MouseButton::Left, ElementState::Pressed, Hit::Control(control)) => {
                bar.press(control);
                window.request_redraw();
            }
            (MouseButton::Left, ElementState::Pressed, Hit::Bar) => {
                let now = Instant::now();
                if self
                    .last_bar_click
                    .is_some_and(|last| now.duration_since(last) <= DOUBLE_CLICK)
                {
                    self.last_bar_click = None;
                    window.set_maximized(!bar.maximized());
                } else {
                    self.last_bar_click = Some(now);
                    let _ = window.drag_window();
                }
            }
            (MouseButton::Right, ElementState::Pressed, Hit::Bar) => {
                if let Some(pointer) = self.pointer {
                    window.show_window_menu(pointer);
                }
            }
            _ => {}
        }
        true
    }

    fn mouse(&mut self, action: Mouse) {
        let Some(mut pointer) = self.pointer else {
            return;
        };
        pointer.y -= f64::from(self.offset());
        let Some(terminal) = &self.terminal else {
            return;
        };
        let Ok(size) = terminal.backend().size() else {
            return;
        };
        let Some((column, row)) = grid_position(pointer, self.cell, (size.width, size.height))
        else {
            return;
        };
        self.input(Event::Mouse {
            action,
            column,
            row,
            modifiers: self.modifiers,
        });
    }

    fn handle(&mut self, event: WindowEvent) -> Result<(), Error> {
        match event {
            WindowEvent::CloseRequested => {
                self.input(Event::Close);
                self.runtime.stop();
            }
            WindowEvent::Resized(size) => {
                let offset = self.offset();
                if let (Some(bar), Some(window)) = (&mut self.bar, &self.window) {
                    bar.set_width(size.width);
                    bar.set_maximized(window.is_maximized());
                }
                if let Some(terminal) = &mut self.terminal
                    && size.width > 0
                    && size.height > 0
                {
                    terminal.backend_mut().resize(
                        size.width.max(self.cell.0),
                        size.height.max(offset + self.cell.1),
                    );
                    self.resized()?;
                }
            }
            WindowEvent::ScaleFactorChanged { .. } => self.build()?,
            WindowEvent::RedrawRequested => {
                if let (Some(terminal), Some(window)) = (&mut self.terminal, &self.window)
                    && window.inner_size().width > 0
                    && window.inner_size().height > 0
                {
                    self.runtime.invalidate();
                    if let Some(image) = self.bar.as_mut().and_then(TitleBar::render_if_dirty) {
                        terminal.backend_mut().post_processor_mut().set_bar(image);
                    }
                    terminal
                        .backend_mut()
                        .post_processor_mut()
                        .set_layers(self.runtime.raster_layers(), self.cell);
                    self.runtime.draw(terminal)?;
                    // Layers that depend on the layout computed while drawing
                    // appear in the next frame instead of waiting for input.
                    if terminal
                        .backend_mut()
                        .post_processor_mut()
                        .set_layers(self.runtime.raster_layers(), self.cell)
                    {
                        window.request_redraw();
                    }
                }
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                let state = modifiers.state();
                self.modifiers = Modifiers {
                    shift: state.shift_key(),
                    control: state.control_key(),
                    alt: state.alt_key(),
                    super_key: state.super_key(),
                };
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic: false,
                ..
            } => {
                let state = match event.state {
                    ElementState::Released => KeyState::Release,
                    ElementState::Pressed if event.repeat => KeyState::Repeat,
                    ElementState::Pressed => KeyState::Press,
                };
                if let Some(key) = normalize_key(&event.logical_key) {
                    self.input(Event::Key(
                        Chord {
                            key,
                            modifiers: self.modifiers,
                        },
                        state,
                    ));
                }
                if let Some(text) = typed_text(event.text.as_deref(), self.modifiers, state) {
                    self.input(Event::Text(text));
                }
            }
            WindowEvent::Ime(Ime::Commit(text)) => self.input(Event::Text(text)),
            WindowEvent::Ime(Ime::Preedit(text, cursor)) => {
                self.input(Event::Composition { text, cursor });
            }
            WindowEvent::Ime(Ime::Disabled) => self.input(Event::Composition {
                text: String::new(),
                cursor: None,
            }),
            WindowEvent::Focused(value) => {
                if let Some(bar) = &mut self.bar {
                    bar.set_focused(value);
                    self.redraw_bar();
                }
                if !value {
                    self.pressed.clear();
                    self.modifiers = Modifiers::default();
                }
                self.input(Event::Focus(value));
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.pointer = Some(position);
                if self.bar_pointer(None) {
                    return Ok(());
                }
                self.mouse(
                    self.pressed
                        .last()
                        .copied()
                        .map_or(Mouse::Move, Mouse::Drag),
                );
            }
            WindowEvent::CursorLeft { .. } => {
                self.pointer = None;
                if let Some(bar) = &mut self.bar
                    && bar.set_pointer(None)
                {
                    self.redraw_bar();
                }
            }
            WindowEvent::MouseInput { button, state, .. } => {
                if self.bar_pointer(Some((button, state))) {
                    return Ok(());
                }
                let button = match button {
                    MouseButton::Left => Button::Left,
                    MouseButton::Middle => Button::Middle,
                    MouseButton::Right => Button::Right,
                    _ => return Ok(()),
                };
                match state {
                    ElementState::Pressed => {
                        if !self.pressed.contains(&button) {
                            self.pressed.push(button);
                        }
                        self.mouse(Mouse::Press(button));
                    }
                    ElementState::Released => {
                        self.pressed.retain(|held| *held != button);
                        self.mouse(Mouse::Release(button));
                    }
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let (x, y) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (f64::from(x), f64::from(y)),
                    MouseScrollDelta::PixelDelta(position) => (position.x, position.y),
                };
                self.mouse(Mouse::Scroll {
                    horizontal: direction(x),
                    vertical: direction(y),
                });
            }
            _ => {}
        }
        Ok(())
    }
}

fn direction(value: f64) -> i8 {
    i8::from(value > 0.0) - i8::from(value < 0.0)
}

fn grid_position(
    point: PhysicalPosition<f64>,
    cell: (u32, u32),
    grid: (u16, u16),
) -> Option<(u16, u16)> {
    let col = point.x / f64::from(cell.0);
    let row = point.y / f64::from(cell.1);
    (col >= 0.0 && row >= 0.0 && col < f64::from(grid.0) && row < f64::from(grid.1))
        .then_some((col as u16, row as u16))
}

/// Texto confirmado por uma tecla, com caixa e acentos de teclas mortas.
///
/// Atalhos (Ctrl sem AltGr, Super) e caracteres de controle não viram texto:
/// chegam só como [`Event::Key`].
fn typed_text(text: Option<&str>, modifiers: Modifiers, state: KeyState) -> Option<String> {
    let text = text?;
    (state != KeyState::Release
        && !modifiers.super_key
        && (!modifiers.control || modifiers.alt)
        && !text.is_empty()
        && !text.chars().any(char::is_control))
    .then(|| text.to_owned())
}

fn normalize_key(key: &WindowKey) -> Option<Key> {
    if let WindowKey::Character(value) = key {
        let mut chars = value.chars();
        let ch = chars.next()?;
        return chars
            .next()
            .is_none()
            .then_some(Key::Char(ch.to_ascii_lowercase()));
    }
    let WindowKey::Named(key) = key else {
        return None;
    };
    Some(match key {
        NamedKey::Escape => Key::Escape,
        NamedKey::Enter => Key::Enter,
        NamedKey::Tab => Key::Tab,
        NamedKey::Backspace => Key::Backspace,
        NamedKey::Delete => Key::Delete,
        NamedKey::Insert => Key::Insert,
        NamedKey::ArrowUp => Key::Up,
        NamedKey::ArrowDown => Key::Down,
        NamedKey::ArrowLeft => Key::Left,
        NamedKey::ArrowRight => Key::Right,
        NamedKey::Home => Key::Home,
        NamedKey::End => Key::End,
        NamedKey::PageUp => Key::PageUp,
        NamedKey::PageDown => Key::PageDown,
        NamedKey::Space => Key::Char(' '),
        _ => {
            const FUNCTIONS: [NamedKey; 12] = [
                NamedKey::F1,
                NamedKey::F2,
                NamedKey::F3,
                NamedKey::F4,
                NamedKey::F5,
                NamedKey::F6,
                NamedKey::F7,
                NamedKey::F8,
                NamedKey::F9,
                NamedKey::F10,
                NamedKey::F11,
                NamedKey::F12,
            ];
            Key::Function((FUNCTIONS.iter().position(|name| name == key)? + 1) as u8)
        }
    })
}

impl<A: View<M>, M> ApplicationHandler for Driver<'_, A, M> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let result = (|| -> Result<(), Error> {
            let own = match self.options.decorations {
                Decorations::Rats => true,
                Decorations::System => false,
                Decorations::Auto => is_wayland(event_loop),
            };
            self.bar = own.then(|| TitleBar::new(self.options.title, self.options.font));
            let attributes = Window::default_attributes()
                .with_title(self.options.title)
                .with_decorations(!own)
                .with_inner_size(LogicalSize::new(900, 600))
                .with_min_inner_size(LogicalSize::new(160, 120));
            self.window = Some(Arc::new(event_loop.create_window(attributes)?));
            self.build()
        })();
        if let Err(err) = result {
            self.error = Some(err);
            event_loop.exit();
        }
    }

    fn suspended(&mut self, _: &ActiveEventLoop) {
        self.terminal = None;
        self.window = None;
        self.pointer = None;
        self.pressed.clear();
        self.modifiers = Modifiers::default();
        self.cursor = CursorIcon::Default;
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if self.window.as_ref().is_none_or(|window| window.id() != id) {
            return;
        }
        if let Err(err) = self.handle(event) {
            self.error = Some(err);
            event_loop.exit();
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        self.runtime.advance(now);
        if self.runtime.exiting() {
            event_loop.exit();
            return;
        }
        if let Some(window) = &self.window
            && self.runtime.needs_draw()
        {
            window.request_redraw();
        }
        event_loop.set_control_flow(ControlFlow::WaitUntil(now + self.runtime.wait_time()));
    }
}

/// No Wayland o compositor não diz se desenha molduras antes de a janela
/// existir; o GNOME nunca desenha, então a barra rats é o padrão ali.
#[cfg(all(
    unix,
    not(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "android",
        target_os = "redox",
        target_family = "wasm"
    ))
))]
fn is_wayland(event_loop: &ActiveEventLoop) -> bool {
    use winit::platform::wayland::ActiveEventLoopExtWayland;
    event_loop.is_wayland()
}

#[cfg(not(all(
    unix,
    not(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "android",
        target_os = "redox",
        target_family = "wasm"
    ))
)))]
fn is_wayland(_: &ActiveEventLoop) -> bool {
    false
}

/// Abre uma janela. Chame na thread principal das plataformas desktop.
pub fn run<A: View<M>, M>(runtime: Runtime<A, M>, options: Options<'_>) -> Result<(), Error> {
    let mut driver = Driver {
        runtime,
        options,
        window: None,
        terminal: None,
        error: None,
        cell: (0, 0),
        modifiers: Modifiers::default(),
        pointer: None,
        pressed: Vec::new(),
        bar: None,
        cursor: CursorIcon::Default,
        last_bar_click: None,
    };
    EventLoop::new()?.run_app(&mut driver)?;
    driver.error.take().map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texto_digitado_preserva_caixa_e_acento_e_ignora_atalhos() {
        let none = Modifiers::default();
        let ctrl = Modifiers {
            control: true,
            ..none
        };
        let altgr = Modifiers {
            control: true,
            alt: true,
            ..none
        };
        let press = KeyState::Press;
        assert_eq!(typed_text(Some("Ã"), none, press).as_deref(), Some("Ã"));
        assert_eq!(
            typed_text(Some("ç"), none, KeyState::Repeat).as_deref(),
            Some("ç")
        );
        assert_eq!(typed_text(Some("€"), altgr, press).as_deref(), Some("€"));
        assert_eq!(typed_text(Some("a"), none, KeyState::Release), None);
        assert_eq!(typed_text(Some("k"), ctrl, press), None);
        assert_eq!(
            typed_text(
                Some("a"),
                Modifiers {
                    super_key: true,
                    ..none
                },
                press
            ),
            None
        );
        assert_eq!(typed_text(Some("\r"), none, press), None);
        assert_eq!(typed_text(Some("\u{8}"), none, press), None);
        assert_eq!(typed_text(Some(""), none, press), None);
        assert_eq!(typed_text(None, none, press), None);
    }

    #[test]
    fn maps_cell_positions_without_including_unused_margins() {
        assert_eq!(
            grid_position(PhysicalPosition::new(15.0, 30.0), (8, 16), (2, 2)),
            Some((1, 1))
        );
        assert_eq!(
            grid_position(PhysicalPosition::new(16.0, 30.0), (8, 16), (2, 2)),
            None
        );
        assert_eq!(
            grid_position(PhysicalPosition::new(-1.0, 30.0), (8, 16), (2, 2)),
            None
        );
    }
}
