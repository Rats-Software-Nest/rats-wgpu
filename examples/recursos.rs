//! Estilos, fontes de reserva, título e clipboard.
//!
//! Digite para mudar o título, use Ctrl+C para copiá-lo, Ctrl+V para colar no
//! fim dele e Escape para sair.

use ratatui::{
    Frame,
    style::{Style, Stylize},
    text::{Line, Text},
};
use rats_core::{AppInfo, Application, Error, Update};
use rats_input::{Chord, Event as Input, Key, KeyState, Modifiers};
use rats_runtime::{Clipboard, Event, Runtime, View};
use rats_wgpu::{Decorations, Options, SystemFonts, WindowResources, WindowTitle};
use std::{
    io,
    num::{NonZeroU32, NonZeroUsize},
    time::Duration,
};

struct Demo {
    text: String,
    title: WindowTitle,
    clipboard: Option<Clipboard>,
    notice: String,
}

impl Application for Demo {
    type Event = Event<()>;

    fn info(&self) -> AppInfo {
        AppInfo {
            id: "recursos",
            name: "rats",
            version: env!("CARGO_PKG_VERSION"),
        }
    }

    fn update(&mut self, event: Self::Event) -> Update {
        const CONTROL: Modifiers = Modifiers {
            shift: false,
            control: true,
            alt: false,
            super_key: false,
        };
        let Event::Input(input) = event else {
            return Update::Idle;
        };
        match input {
            Input::Key(Chord { key, modifiers }, KeyState::Press | KeyState::Repeat) => {
                match (key, modifiers) {
                    (Key::Escape, _) => return Update::Exit,
                    (Key::Backspace, _) => {
                        self.text.pop();
                    }
                    (Key::Char('c'), CONTROL) => {
                        self.clipboard = Some(Clipboard::Write(self.text.clone()));
                    }
                    (Key::Char('v'), CONTROL) => self.clipboard = Some(Clipboard::Read),
                    _ => return Update::Idle,
                }
            }
            Input::Text(text) | Input::Paste(text) => self.text.push_str(&text),
            Input::ClipboardError(error) => self.notice = error,
            _ => return Update::Idle,
        }
        self.title.set(&self.text);
        Update::Draw
    }
}

impl View<()> for Demo {
    fn draw(&self, frame: &mut Frame<'_>) {
        let sample = "Título: rats 0123 ação";
        let text = Text::from(vec![
            Line::from(sample),
            Line::from(sample.bold()),
            Line::from(sample.italic()),
            Line::from(sample.bold().italic()),
            Line::from("漢字 かな Ω ∮ ⠿ ▟▙ ✔ │ fim"),
            Line::default(),
            Line::from(format!("> {}", self.text)),
            Line::from(self.notice.as_str()),
        ]);
        frame.render_widget(text.style(Style::new().white().on_black()), frame.area());
    }

    fn take_clipboard_request(&mut self) -> Option<Clipboard> {
        self.clipboard.take()
    }
}

fn main() -> Result<(), Error> {
    let mut arguments = std::env::args().skip(1);
    let family = arguments
        .next()
        .unwrap_or_else(|| "MonaspiceXe Nerd Font Mono".into());
    let decorations = if arguments.next().as_deref() == Some("--barra-rats") {
        Decorations::Rats
    } else {
        Decorations::Auto
    };
    let system = SystemFonts::load();
    let font = system
        .monospace(&family)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "nenhuma fonte monoespaçada"))?;
    let fallbacks: Vec<_> = ["DejaVu Sans Mono", "Noto Sans CJK JP", "Unifont-JP"]
        .iter()
        .filter_map(|name| system.family(name))
        .collect();
    let fallbacks: Vec<_> = fallbacks
        .iter()
        .map(|family| family.regular.as_slice())
        .collect();
    let title = WindowTitle::default();
    let demo = Demo {
        text: String::new(),
        title: title.clone(),
        clipboard: None,
        notice: String::new(),
    };
    let (runtime, _) = Runtime::new(demo, Duration::from_millis(500), NonZeroUsize::MIN);
    rats_wgpu::run_with_resources(
        runtime,
        Options {
            title: "recursos",
            font: &font.regular,
            logical_font_height: NonZeroU32::new(28).unwrap(),
            decorations,
        },
        WindowResources {
            styles: font.styles(),
            fallback_fonts: &fallbacks,
            title: Some(title),
            ..WindowResources::default()
        },
    )
}
