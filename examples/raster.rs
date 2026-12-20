//! Camadas raster sobre a grade: ajuste, transparência e rolagem.
//!
//! `cargo run --example raster -- /caminho/MonaspiceXeNerdFontMono-Regular.otf`
//! Setas para cima e para baixo rolam; Escape encerra.

use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    widgets::{Block, Paragraph},
};
use rats_core::{AppInfo, Application, Error, Update};
use rats_input::{Chord, Event as Input, Key, KeyState};
use rats_runtime::{Event, Fit, PixelMetrics, Placement, RasterLayer, Runtime, View};
use std::{
    cell::Cell,
    io,
    num::{NonZeroU32, NonZeroUsize},
    sync::Arc,
    time::Duration,
};

/// Gradiente com um círculo semitransparente, gerado em memória.
fn sample(width: u32, height: u32) -> Arc<[u8]> {
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let dx = x as f32 / width as f32 - 0.5;
            let dy = y as f32 / height as f32 - 0.5;
            let inside = dx * dx + dy * dy < 0.12;
            let alpha = if inside { 255 } else { 120 };
            rgba.extend([
                (x * 255 / width) as u8,
                (y * 255 / height) as u8,
                if inside { 0x22 } else { 0xcc },
                alpha,
            ]);
        }
    }
    rgba.into()
}

struct Demo {
    image: Arc<[u8]>,
    scroll: i32,
    metrics: Option<PixelMetrics>,
    areas: Cell<[Rect; 3]>,
}

impl Application for Demo {
    type Event = Event<()>;

    fn info(&self) -> AppInfo {
        AppInfo {
            id: "raster",
            name: "rats raster",
            version: env!("CARGO_PKG_VERSION"),
        }
    }

    fn update(&mut self, event: Self::Event) -> Update {
        let Event::Input(input) = event else {
            return Update::Idle;
        };
        match input {
            Input::Close => Update::Exit,
            Input::Key(Chord { key, .. }, KeyState::Press | KeyState::Repeat) => match key {
                Key::Escape => Update::Exit,
                Key::Up => {
                    self.scroll -= 1;
                    Update::Draw
                }
                Key::Down => {
                    self.scroll += 1;
                    Update::Draw
                }
                _ => Update::Idle,
            },
            _ => Update::Idle,
        }
    }
}

impl View<()> for Demo {
    fn draw(&self, frame: &mut Frame<'_>) {
        let [header, body] =
            Layout::vertical([Constraint::Length(2), Constraint::Min(1)]).areas(frame.area());
        let metrics = self.metrics.map_or("sem métricas".into(), |m| {
            format!(
                "célula {}x{} px, escala {}",
                m.cell_width, m.cell_height, m.scale_factor
            )
        });
        frame.render_widget(
            Paragraph::new(format!("Fill | Contain | Cover · setas rolam · {metrics}")),
            header,
        );
        let columns = Layout::horizontal([Constraint::Ratio(1, 3); 3]).split(body);
        let mut inner = [Rect::default(); 3];
        for (i, (area, title)) in columns.iter().zip(["Fill", "Contain", "Cover"]).enumerate() {
            let block = Block::bordered().title(title);
            inner[i] = block.inner(*area);
            frame.render_widget(block, *area);
        }
        self.areas.set(inner);
    }

    fn raster_layers(&self) -> Vec<RasterLayer> {
        let fits = [Fit::Fill, Fit::Contain, Fit::Cover];
        self.areas
            .get()
            .into_iter()
            .zip(fits)
            .filter_map(|(viewport, fit)| {
                let placement = Placement {
                    y: i32::from(viewport.y) + 1 - self.scroll,
                    height: viewport.height.saturating_sub(2).max(1),
                    ..Placement::from(viewport)
                };
                RasterLayer::new(viewport, 320, 200, self.image.clone())?
                    .with_placement(placement)
                    .map(|layer| layer.with_fit(fit))
            })
            .collect()
    }

    fn pixel_metrics_changed(&mut self, metrics: PixelMetrics) {
        self.metrics = Some(metrics);
    }
}

fn main() -> Result<(), Error> {
    let font = std::env::args_os()
        .nth(1)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "informe o caminho da fonte"))?;
    let font = std::fs::read(font)?;
    let app = Demo {
        image: sample(320, 200),
        scroll: 0,
        metrics: None,
        areas: Cell::default(),
    };
    let title = app.info().name;
    let (runtime, _) = Runtime::new(app, Duration::from_millis(250), NonZeroUsize::MIN);
    rats_wgpu::run(
        runtime,
        rats_wgpu::Options {
            title,
            font: &font,
            logical_font_height: NonZeroU32::new(18).unwrap(),
        },
    )
}
