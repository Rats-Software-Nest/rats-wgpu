use ratatui::Frame;
use rats_core::{AppInfo, Application, Error, Update};
use rats_input::{Chord, Event as Input, Key, KeyState};
use rats_runtime::{Event, Runtime, View};
use rats_theme::Theme;
use std::{
    io,
    num::{NonZeroU32, NonZeroUsize},
    time::Duration,
};

#[derive(Default)]
struct Demo(Theme);

impl Application for Demo {
    type Event = Event<()>;

    fn info(&self) -> AppInfo {
        AppInfo {
            id: "dual",
            name: "rats",
            version: env!("CARGO_PKG_VERSION"),
        }
    }

    fn update(&mut self, event: Self::Event) -> Update {
        match event {
            Event::Input(
                Input::Key(
                    Chord {
                        key: Key::Escape, ..
                    },
                    KeyState::Press,
                )
                | Input::Close,
            ) => Update::Exit,
            _ => Update::Idle,
        }
    }
}

impl View<()> for Demo {
    fn draw(&self, frame: &mut Frame<'_>) {
        frame.render_widget(
            rats_widgets::Button {
                label: "rats · Escape para sair",
                theme: &self.0,
                focused: true,
            },
            frame.area(),
        );
    }
}

fn main() -> Result<(), Error> {
    let arg = std::env::args_os().nth(1).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "informe o caminho da fonte ou passe --terminal",
        )
    })?;
    let app = Demo::default();
    let title = app.info().name;
    let (runtime, _) = Runtime::new(app, Duration::from_millis(250), NonZeroUsize::MIN);
    if arg == "--terminal" {
        rats_terminal::run(runtime)?;
    } else {
        let font = std::fs::read(arg)?;
        rats_wgpu::run(
            runtime,
            rats_wgpu::Options {
                title,
                font: &font,
                logical_font_height: NonZeroU32::new(18).unwrap(),
                decorations: rats_wgpu::Decorations::Auto,
            },
        )?;
    }
    Ok(())
}
