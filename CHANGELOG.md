# Histórico

## Não lançado

- Texto composto: a janela entrega `Event::Text` com o texto de cada tecla (maiúsculas e acentos de teclas mortas preservados) e as entradas do IME (`Event::Composition` durante a composição e `Event::Text` ao confirmar). Atalhos com Ctrl (sem AltGr) ou Super e caracteres de controle continuam só como `Event::Key`. Base: a branch `feat/rtm-wgpu-compat`.
- Barra de título rats: no Wayland a janela desenha a própria barra em vez da do `sctk-adwaita`, com as medidas do `window-controls.css` do rats-gtk-theme (círculos de 18 px numa área de 26 px, centros a 29 px, fechar a 18 px da borda, 14 px ao pressionar), barra de 46 px mais linha de 1 px e as cores dos papéis do rats Original v1 (fundo `base.superficie`, `base.fundo` sem foco). Arrastar, clique duplo para maximizar, menu da janela no botão direito e redimensionamento por uma faixa de 4 px nas bordas. O título usa a fonte da aplicação a 11 pt medidos no em (como o GTK), com negrito sintético. **Mudança incompatível:** `Options` ganhou o campo `decorations` (`Decorations::Auto`, `System` ou `Rats`).
- Camada raster: o `Present` compõe as `RasterLayer` da aplicação sobre a grade, com textura sRGB, filtro linear, alfa, `Fit`, `Placement` rolável e recorte calculados por `RasterLayer::project`. Texturas são reaproveitadas enquanto o buffer de pixels for o mesmo; imagens acima do limite da GPU são reduzidas por média em vez de descartadas. Camadas que dependem do layout do quadro aparecem no quadro seguinte sem esperar entrada. O backend informa `PixelMetrics` ao abrir a janela e ao mudar a escala. Exemplo `raster`. Base: a composição da branch `feat/rtm-wgpu-compat`.
- Dependências rats (rats-core, rats-input, rats-runtime, rats-terminal, rats-widgets, rats-theme) trocadas de `path = "../…"` por `git` com tag ou `rev` fixo, para o crate resolver como dependência Git. O CI deixa de clonar as irmãs lado a lado.

## 0.1.0

Janela winit, renderização de células pela GPU, dimensionamento por escala, entrada compartilhada e tipografia fornecida pela aplicação. Unicode e ícones dependem da cobertura da fonte. O cursor nativo da interface segue a limitação do renderer upstream.
