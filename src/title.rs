//! Título que a aplicação muda com a janela aberta.

use std::{cell::RefCell, rc::Rc};

/// Título da janela. As cópias compartilham o mesmo valor: entregue uma em
/// [`WindowResources`](crate::WindowResources) e guarde outra na aplicação.
///
/// ```
/// let title = rats_wgpu::WindowTitle::default();
/// title.set("notas.md");
/// ```
#[derive(Clone, Debug, Default)]
pub struct WindowTitle(Rc<RefCell<Option<String>>>);

impl WindowTitle {
    /// Troca o título no próximo passo do ciclo da janela. Caracteres de controle
    /// viram espaços, porque o texto pode vir de um programa ou de um arquivo.
    pub fn set(&self, title: &str) {
        let title = title.replace(char::is_control, " ");
        *self.0.borrow_mut() = Some(title);
    }

    /// O valor definido desde a última chamada.
    pub(crate) fn take(&self) -> Option<String> {
        self.0.borrow_mut().take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delivers_only_the_latest_value_once() {
        let title = WindowTitle::default();
        let window = title.clone();
        assert_eq!(window.take(), None);
        title.set("um");
        title.set("dois\n\u{1b}três");
        assert_eq!(window.take().as_deref(), Some("dois  três"));
        assert_eq!(window.take(), None);
    }
}
