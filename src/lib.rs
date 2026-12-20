//! Janela nativa winit com renderização de células Ratatui via wgpu.
//!
//! Além da grade, o backend compõe as camadas RGBA devolvidas por
//! [`rats_runtime::View::raster_layers`] (imagens, fórmulas e diagramas
//! rasterizados pela aplicação), com filtro linear, transparência e recorte.
//! O tamanho da célula em pixels chega à aplicação por
//! [`rats_runtime::View::pixel_metrics_changed`] ao abrir a janela e a cada
//! mudança de escala.

mod present;

use present::Present;
use ratatui::{Terminal, backend::Backend};
use ratatui_wgpu::{Builder, Dimensions, Font, WgpuBackend};
use rats_core::Error;
use rats_input::{Button, Chord, Event, Key, KeyState, Modifiers, Mouse};
use rats_runtime::{PixelMetrics, Runtime, View};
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
        self.runtime.set_pixel_metrics(PixelMetrics {
            cell_width: width,
            cell_height: height,
            scale_factor: window.scale_factor(),
        });
        let size = window.inner_size();
        self.terminal = None;
        let backend = pollster::block_on(
            Builder::<Present>::from_font(font)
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
            WindowEvent::CloseRequested => {
                self.input(Event::Close);
                self.runtime.stop();
            }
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
            }
            WindowEvent::Focused(value) => {
                if !value {
                    self.pressed.clear();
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
            let attributes = Window::default_attributes()
                .with_title(self.options.title)
                .with_inner_size(LogicalSize::new(900, 600));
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
    };
    EventLoop::new()?.run_app(&mut driver)?;
    driver.error.take().map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;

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
