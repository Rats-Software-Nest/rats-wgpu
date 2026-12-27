//! Fontes instaladas no sistema e o conjunto que o renderizador recebe.

use fontdb::{Database, Family, Query, Stretch, Style, Weight};
use ratatui_wgpu::Font;
use std::{borrow::Cow, io};
use ttf_parser::{Face, RawFace, Tag};

/// Variações da fonte principal. Um estilo sem fonte própria usa a regular, e
/// nesse caso o negrito fica igual ao texto comum.
#[derive(Clone, Copy, Debug, Default)]
pub struct FontStyles<'a> {
    pub bold: Option<&'a [u8]>,
    pub italic: Option<&'a [u8]>,
    pub bold_italic: Option<&'a [u8]>,
}

/// Bytes de uma família instalada.
#[derive(Clone)]
pub struct FontFamily {
    pub regular: Vec<u8>,
    pub bold: Option<Vec<u8>>,
    pub italic: Option<Vec<u8>>,
    pub bold_italic: Option<Vec<u8>>,
}

impl FontFamily {
    /// As variações, no formato de [`WindowResources`](crate::WindowResources).
    pub fn styles(&self) -> FontStyles<'_> {
        FontStyles {
            bold: self.bold.as_deref(),
            italic: self.italic.as_deref(),
            bold_italic: self.bold_italic.as_deref(),
        }
    }
}

/// Fontes instaladas. A leitura percorre os diretórios do sistema, então guarde
/// o valor em vez de repetir a chamada.
///
/// Só a primeira fonte de um arquivo `.ttc` é utilizável.
pub struct SystemFonts(Database);

impl SystemFonts {
    pub fn load() -> Self {
        let mut fonts = Database::new();
        fonts.load_system_fonts();
        Self(fonts)
    }

    /// Procura uma família pelo nome exato.
    pub fn family(&self, name: &str) -> Option<FontFamily> {
        let regular = self.0.query(&Query {
            families: &[Family::Name(name)],
            ..Query::default()
        })?;
        self.with_styles(regular)
    }

    /// Procura a família preferida e, sem ela, a monoespaçada do sistema ou
    /// qualquer outra que seja.
    pub fn monospace(&self, preferred: &str) -> Option<FontFamily> {
        self.0
            .query(&Query {
                families: &[Family::Name(preferred), Family::Monospace],
                ..Query::default()
            })
            .into_iter()
            .chain(
                self.0
                    .faces()
                    .filter(|face| face.monospaced)
                    .map(|face| face.id),
            )
            .find_map(|id| self.with_styles(id))
    }

    fn with_styles(&self, regular: fontdb::ID) -> Option<FontFamily> {
        let name = &self.0.face(regular)?.families.first()?.0;
        Some(FontFamily {
            regular: self.bytes(regular)?,
            bold: self.style(name, true, false),
            italic: self.style(name, false, true),
            bold_italic: self.style(name, true, true),
        })
    }

    /// A consulta devolve a fonte mais próxima, que pode não ter o estilo.
    fn style(&self, name: &str, bold: bool, italic: bool) -> Option<Vec<u8>> {
        let id = self.0.query(&Query {
            families: &[Family::Name(name)],
            weight: if bold { Weight::BOLD } else { Weight::NORMAL },
            stretch: Stretch::Normal,
            style: if italic { Style::Italic } else { Style::Normal },
        })?;
        let face = self.0.face(id)?;
        let matches =
            (face.weight >= Weight::SEMIBOLD) == bold && (face.style != Style::Normal) == italic;
        matches.then(|| self.bytes(id)).flatten()
    }

    fn bytes(&self, id: fontdb::ID) -> Option<Vec<u8>> {
        self.0
            .with_face_data(id, |bytes, index| (index == 0).then(|| bytes.to_vec()))?
    }
}

/// Localiza uma fonte instalada, com fallback para a monoespaçada do sistema.
/// Para mais de uma fonte, ou para ter o negrito, use [`SystemFonts`].
pub fn system_monospace(preferred: &str) -> Option<Vec<u8>> {
    SystemFonts::load()
        .monospace(preferred)
        .map(|family| family.regular)
}

/// Fontes já verificadas, com a mesma largura de célula.
pub(crate) struct FontSet<'a> {
    regular: Vec<Cow<'a, [u8]>>,
    bold: Option<Cow<'a, [u8]>>,
    italic: Option<Cow<'a, [u8]>>,
    bold_italic: Option<Cow<'a, [u8]>>,
}

impl<'a> FontSet<'a> {
    pub fn new(main: &'a [u8], styles: FontStyles<'a>, fallbacks: &[&'a [u8]]) -> io::Result<Self> {
        let metrics = Metrics::read(main).ok_or_else(|| invalid("fonte inválida"))?;
        if metrics.advance == 0 {
            return Err(invalid("fonte sem métricas de célula utilizáveis"));
        }
        let fit =
            |bytes| fit_cell(bytes, &metrics).ok_or_else(|| invalid("fonte adicional inválida"));
        let mut regular = vec![Cow::Borrowed(main)];
        for bytes in fallbacks {
            regular.push(fit(bytes)?);
        }
        Ok(Self {
            regular,
            bold: styles.bold.map(fit).transpose()?,
            italic: styles.italic.map(fit).transpose()?,
            bold_italic: styles.bold_italic.map(fit).transpose()?,
        })
    }

    pub fn main(&self) -> Option<Font<'_>> {
        self.regular().next()
    }

    /// A principal e depois as de reserva.
    pub fn regular(&self) -> impl Iterator<Item = Font<'_>> {
        fonts(&self.regular)
    }

    pub fn bold(&self) -> impl Iterator<Item = Font<'_>> {
        fonts(&self.bold)
    }

    pub fn italic(&self) -> impl Iterator<Item = Font<'_>> {
        fonts(&self.italic)
    }

    pub fn bold_italic(&self) -> impl Iterator<Item = Font<'_>> {
        fonts(&self.bold_italic)
    }
}

/// Os bytes já foram verificados ao criar o conjunto.
fn fonts<'a>(bytes: impl IntoIterator<Item = &'a Cow<'a, [u8]>>) -> impl Iterator<Item = Font<'a>> {
    bytes.into_iter().filter_map(|bytes| Font::new(bytes))
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

/// O que define a largura da célula no ratatui-wgpu.
struct Metrics {
    /// Glifo do `m`, ou o primeiro se a fonte não o tem.
    glyph: u16,
    advance: u16,
    height: u16,
}

impl Metrics {
    fn read(bytes: &[u8]) -> Option<Self> {
        let face = Face::parse(bytes, 0).ok()?;
        let glyph = face.glyph_index('m').unwrap_or_default();
        Some(Self {
            glyph: glyph.0,
            advance: face.glyph_hor_advance(glyph).unwrap_or_default(),
            height: u16::try_from(face.height()).ok().filter(|h| *h > 0)?,
        })
    }
}

/// O ratatui-wgpu usa a menor largura do `m` entre todas as fontes, então uma
/// fonte de reserva estreita encolheria a grade inteira. Aumentar esse avanço
/// nela evita isso, e o `m` dela não é usado: a principal já o tem.
fn fit_cell<'a>(bytes: &'a [u8], main: &Metrics) -> Option<Cow<'a, [u8]>> {
    let metrics = Metrics::read(bytes)?;
    let (advance, height) = (u32::from(metrics.advance), u32::from(metrics.height));
    let (main_advance, main_height) = (u32::from(main.advance), u32::from(main.height));
    if advance * main_height >= main_advance * height {
        return Some(Cow::Borrowed(bytes));
    }
    // A folga cobre o arredondamento da escala.
    let needed = u16::try_from((main_advance * height).div_ceil(main_height) + 1).ok()?;
    let raw = RawFace::parse(bytes, 0).ok()?;
    let hhea = raw.table(Tag::from_bytes(b"hhea"))?;
    let count = u16::from_be_bytes(hhea.get(34..36)?.try_into().ok()?);
    let hmtx = raw.table(Tag::from_bytes(b"hmtx"))?;
    // Depois do último avanço, os outros glifos repetem o valor dele.
    let start = hmtx.as_ptr() as usize - bytes.as_ptr() as usize
        + usize::from(metrics.glyph.min(count.checked_sub(1)?)) * 4;
    let mut bytes = bytes.to_vec();
    bytes
        .get_mut(start..start + 2)?
        .copy_from_slice(&needed.to_be_bytes());
    Some(Cow::Owned(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fonte mínima, com um glifo vazio.
    fn font(advance: u16, height: i16) -> Vec<u8> {
        let mut head = vec![0; 54];
        head[12..16].copy_from_slice(&0x5F0F_3CF5_u32.to_be_bytes());
        head[18..20].copy_from_slice(&1000_u16.to_be_bytes());
        let mut hhea = vec![0; 36];
        hhea[4..6].copy_from_slice(&height.to_be_bytes());
        hhea[34..36].copy_from_slice(&1_u16.to_be_bytes());
        let mut hmtx = advance.to_be_bytes().to_vec();
        hmtx.extend([0, 0]);
        let maxp = [0, 0, 0x50, 0, 0, 1].to_vec();
        let tables = [
            (b"head", head),
            (b"hhea", hhea),
            (b"hmtx", hmtx),
            (b"maxp", maxp),
        ];
        let mut font = vec![0, 1, 0, 0, 0, 4, 0, 0, 0, 0, 0, 0];
        let mut data = Vec::new();
        for (tag, table) in tables {
            font.extend(tag);
            font.extend([0; 4]);
            font.extend((12 + 4 * 16 + data.len() as u32).to_be_bytes());
            font.extend((table.len() as u32).to_be_bytes());
            data.extend(&table);
            data.resize(data.len().next_multiple_of(4), 0);
        }
        font.extend(data);
        font
    }

    fn cell(bytes: &[u8], height: u32) -> u32 {
        let metrics = Metrics::read(bytes).unwrap();
        (f32::from(metrics.advance) * (height as f32 / f32::from(metrics.height))) as u32
    }

    #[test]
    fn a_fallback_never_narrows_the_cell() {
        let main = font(600, 1200);
        let metrics = Metrics::read(&main).unwrap();
        for (advance, height) in [(0, 1000), (300, 1000), (599, 1200), (1200, 2500)] {
            let narrow = font(advance, height);
            let fitted = fit_cell(&narrow, &metrics).unwrap();
            assert!(matches!(fitted, Cow::Owned(_)));
            for size in 1..=512 {
                assert!(cell(&fitted, size) >= cell(&main, size), "{advance} {size}");
            }
        }
        for (advance, height) in [(600, 1200), (1000, 1000)] {
            let wide = font(advance, height);
            assert!(matches!(
                fit_cell(&wide, &metrics).unwrap(),
                Cow::Borrowed(_)
            ));
        }
    }

    #[test]
    fn keeps_the_order_and_rejects_invalid_fonts() {
        let (main, other) = (font(600, 1200), font(500, 1000));
        let styles = FontStyles {
            bold: Some(&other),
            ..FontStyles::default()
        };
        let set = FontSet::new(&main, styles, &[&other, &other]).unwrap();
        assert_eq!(set.regular().count(), 3);
        assert_eq!(set.bold().count(), 1);
        assert_eq!(set.italic().count() + set.bold_italic().count(), 0);

        let none = FontStyles::default();
        assert!(FontSet::new(b"x", none, &[]).is_err());
        assert!(FontSet::new(&font(0, 1200), none, &[]).is_err());
        assert!(FontSet::new(&font(600, 0), none, &[]).is_err());
        assert!(FontSet::new(&main, none, &[b"x"]).is_err());
        let styles = FontStyles {
            italic: Some(b"x"),
            ..none
        };
        assert!(FontSet::new(&main, styles, &[]).is_err());
    }
}
