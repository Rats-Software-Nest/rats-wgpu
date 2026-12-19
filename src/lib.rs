//! Janela nativa winit com renderização de células Ratatui via wgpu.

mod present;

use present::Present;
use ratatui::{Terminal, backend::Backend};
use ratatui_wgpu::{Builder, Dimensions, Font, WgpuBackend};
use rats_core::Error;
use rats_input::{Button, Chord, Event, Key, KeyState, Modifiers, Mouse};
use rats_runtime::{Runtime, View};
use std::{io, num::NonZeroU32, sync::Arc, time::Instant};
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalPosition},
    event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::{Key as WindowKey, NamedKey},
    window::{Window, WindowId},
};

/// Configuração inicial. Use bytes da Monaspice Xe Nerd Font Mono instalada pela aplicação.
pub struct Options<'a> {
    pub title: &'a str,
    pub font: &'a [u8],
    pub logical_font_height: NonZeroU32,
}

/// Recursos gráficos opcionais fornecidos pela aplicação.
#[derive(Default)]
pub struct WindowResources<'a> {
    /// Fontes consultadas após a principal, na ordem fornecida.
    pub fallback_fonts: &'a [&'a [u8]],
    /// Ícone RGBA já validado por `winit::window::Icon::from_rgba`.
    pub icon: Option<winit::window::Icon>,
}

/// Localiza uma família instalada, com fallback para a monoespaçada do sistema.
/// A busca lê fontes locais e retorna bytes compatíveis com este backend.
pub fn system_monospace(preferred: &str) -> Option<Vec<u8>> {
    let mut fonts = fontdb::Database::new();
    fonts.load_system_fonts();
    let query = |families: &[fontdb::Family<'_>]| {
        fonts.query(&fontdb::Query {
            families,
            ..Default::default()
        })
    };
    let preferred = query(&[fontdb::Family::Name(preferred), fontdb::Family::Monospace]);
    let fallback = fonts
        .faces()
        .filter(|face| face.monospaced)
        .map(|face| face.id);
    preferred.into_iter().chain(fallback).find_map(|id| {
        fonts
            .with_face_data(id, |bytes, index| (index == 0).then(|| bytes.to_vec()))
            .flatten()
    })
}

struct Driver<'a, A: View<M>, M> {
    runtime: Runtime<A, M>,
    options: Options<'a>,
    resources: WindowResources<'a>,
    window: Option<Arc<Window>>,
    terminal: Option<Terminal<WgpuBackend<'a, 'static, Present>>>,
    error: Option<Error>,
    cell: (u32, u32),
    modifiers: Modifiers,
    pointer: Option<PhysicalPosition<f64>>,
    pressed: Vec<Button>,
    clipboard: Option<arboard::Clipboard>,
    scroll: (f64, f64),
}

impl<A: View<M>, M> Driver<'_, A, M> {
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
        let size = window.inner_size();
        self.terminal = None;
        let mut builder = Builder::<Present>::from_font(font);
        if !self.resources.fallback_fonts.is_empty() {
            let regular = std::iter::once(self.options.font)
                .chain(self.resources.fallback_fonts.iter().copied())
                .map(|bytes| {
                    Font::new(bytes).ok_or_else(|| {
                        io::Error::new(io::ErrorKind::InvalidInput, "fonte de fallback inválida")
                    })
                })
                .collect::<io::Result<Vec<_>>>()?;
            builder = builder.with_regular_fonts(regular);
        }
        let backend = pollster::block_on(
            builder
                .with_font_size_px(height)
                .with_dimensions(Dimensions {
                    width: NonZeroU32::new(size.width.max(width)).unwrap(),
                    height: NonZeroU32::new(size.height.max(height)).unwrap(),
                })
                .build_with_target(window),
        )?;
        self.terminal = Some(Terminal::new(backend)?);
        self.resized()
    }

    fn input(&mut self, event: Event) {
        self.runtime.dispatch(rats_runtime::Event::Input(event));
    }

    fn clipboard(&mut self, request: rats_runtime::Clipboard) {
        let result = (|| {
            if self.clipboard.is_none() {
                self.clipboard = Some(arboard::Clipboard::new()?);
            }
            let clipboard = self.clipboard.as_mut().unwrap();
            match request {
                rats_runtime::Clipboard::Read => {
                    clipboard.get_text().map(|text| Some(Event::Paste(text)))
                }
                rats_runtime::Clipboard::Write(text) => clipboard.set_text(text).map(|()| None),
            }
        })();
        match result {
            Ok(Some(event)) => self.input(event),
            Ok(None) => {}
            Err(err) => self.input(Event::ClipboardError(err.to_string())),
        }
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

    fn mouse(&mut self, action: Mouse) {
        let Some(pointer) = self.pointer else { return };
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
            WindowEvent::CloseRequested => self.runtime.request_window_close(),
            WindowEvent::Resized(size) => {
                if let Some(terminal) = &mut self.terminal
                    && size.width > 0
                    && size.height > 0
                {
                    terminal
                        .backend_mut()
                        .resize(size.width.max(self.cell.0), size.height.max(self.cell.1));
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
                    terminal
                        .backend_mut()
                        .post_processor_mut()
                        .set_layers(self.runtime.raster_layers(), self.cell);
                    self.runtime.draw(terminal)?;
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
                if state != KeyState::Release
                    && !self.modifiers.super_key
                    && (!self.modifiers.control || self.modifiers.alt)
                    && let Some(text) = event.text.as_deref()
                    && !text.is_empty()
                    && !text.chars().any(char::is_control)
                {
                    self.input(Event::Text(text.into()));
                }
            }
            WindowEvent::Ime(winit::event::Ime::Commit(text)) => self.input(Event::Text(text)),
            WindowEvent::Ime(winit::event::Ime::Preedit(text, cursor)) => {
                self.input(Event::Composition { text, cursor })
            }
            WindowEvent::Ime(winit::event::Ime::Disabled) => self.input(Event::Composition {
                text: String::new(),
                cursor: None,
            }),
            WindowEvent::DroppedFile(path) => self.input(Event::DroppedFile(path)),
            WindowEvent::Focused(value) => {
                if !value {
                    self.pressed.clear();
                    self.scroll = (0.0, 0.0);
                    self.modifiers = Modifiers::default();
                }
                self.input(Event::Focus(value));
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.pointer = Some(position);
                self.mouse(
                    self.pressed
                        .last()
                        .copied()
                        .map_or(Mouse::Move, Mouse::Drag),
                );
            }
            WindowEvent::CursorLeft { .. } => self.pointer = None,
            WindowEvent::MouseInput { button, state, .. } => {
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
                    MouseScrollDelta::PixelDelta(position) => (
                        position.x / f64::from(self.cell.0.max(1)),
                        position.y / f64::from(self.cell.1.max(1)),
                    ),
                };
                let horizontal = scroll_steps(&mut self.scroll.0, x);
                let vertical = scroll_steps(&mut self.scroll.1, y);
                if horizontal != 0 || vertical != 0 {
                    self.mouse(Mouse::Scroll {
                        horizontal,
                        vertical,
                    });
                }
            }
            _ => {}
        }
        Ok(())
    }
}

fn scroll_steps(remainder: &mut f64, delta: f64) -> i8 {
    if !delta.is_finite() {
        return 0;
    }
    let sum = *remainder + delta;
    *remainder = sum.fract();
    sum.trunc() as i8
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

impl<A: View<M>, M> ApplicationHandler<()> for Driver<'_, A, M> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let result = (|| -> Result<(), Error> {
            let attributes = Window::default_attributes()
                .with_title(self.options.title)
                .with_window_icon(self.resources.icon.clone())
                .with_inner_size(LogicalSize::new(900, 600));
            #[cfg(any(
                target_os = "linux",
                target_os = "freebsd",
                target_os = "netbsd",
                target_os = "openbsd",
                target_os = "dragonfly"
            ))]
            let attributes = {
                use winit::platform::startup_notify::{
                    EventLoopExtStartupNotify, WindowAttributesExtStartupNotify,
                };
                if let Some(token) = event_loop.read_token_from_env() {
                    attributes.with_activation_token(token)
                } else {
                    attributes
                }
            };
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
        if let Some(request) = self.runtime.take_clipboard_request() {
            self.clipboard(request);
        }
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

/// Abre uma janela. Chame na thread principal das plataformas desktop.
pub fn run<A: View<M>, M>(runtime: Runtime<A, M>, options: Options<'_>) -> Result<(), Error> {
    run_with_resources(runtime, options, WindowResources::default())
}

/// Abre uma janela com ícone e fontes adicionais fornecidos pela aplicação.
pub fn run_with_resources<'a, A: View<M>, M>(
    runtime: Runtime<A, M>,
    options: Options<'a>,
    resources: WindowResources<'a>,
) -> Result<(), Error> {
    let mut driver = Driver {
        runtime,
        options,
        resources,
        window: None,
        terminal: None,
        error: None,
        cell: (0, 0),
        modifiers: Modifiers::default(),
        pointer: None,
        pressed: Vec::new(),
        clipboard: None,
        scroll: (0.0, 0.0),
    };
    let event_loop = EventLoop::<()>::with_user_event().build()?;
    let proxy = event_loop.create_proxy();
    driver.runtime.set_waker(move || {
        let _ = proxy.send_event(());
    });
    event_loop.run_app(&mut driver)?;
    driver.error.take().map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accumulates_partial_wheel_motion() {
        let mut remainder = 0.0;
        assert_eq!(scroll_steps(&mut remainder, 0.25), 0);
        assert_eq!(scroll_steps(&mut remainder, 0.75), 1);
        assert_eq!(scroll_steps(&mut remainder, -2.5), -2);
        assert_eq!(scroll_steps(&mut remainder, -0.5), -1);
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
