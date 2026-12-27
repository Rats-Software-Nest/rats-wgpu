//! Clipboard do sistema para os pedidos do rats-runtime.

use rats_runtime::ClipboardBackend;

/// Aberto só no primeiro pedido. No Linux, o texto copiado fica disponível
/// enquanto a aplicação está aberta.
#[derive(Default)]
pub(crate) struct SystemClipboard(Option<arboard::Clipboard>);

impl SystemClipboard {
    fn with<T>(
        &mut self,
        action: impl FnOnce(&mut arboard::Clipboard) -> Result<T, arboard::Error>,
    ) -> Result<T, String> {
        let clipboard = match &mut self.0 {
            Some(clipboard) => clipboard,
            None => self
                .0
                .insert(arboard::Clipboard::new().map_err(|error| error.to_string())?),
        };
        action(clipboard).map_err(|error| error.to_string())
    }
}

impl ClipboardBackend for SystemClipboard {
    fn read(&mut self) -> Result<String, String> {
        self.with(arboard::Clipboard::get_text)
    }

    fn write(&mut self, text: &str) -> Result<(), String> {
        self.with(|clipboard| clipboard.set_text(text))
    }
}
