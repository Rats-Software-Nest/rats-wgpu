# rats-wgpu

Janela winit, renderização de células pela GPU, dimensionamento por escala, entrada compartilhada e tipografia fornecida pela aplicação. Unicode e ícones dependem da cobertura da fonte. O cursor nativo da interface segue a limitação do renderer upstream.

A janela também compõe as camadas raster da aplicação (`View::raster_layers` do rats-runtime): imagens, fórmulas e diagramas em RGBA, desenhados sobre a grade com filtro linear, transparência, `Fit` (`Fill`, `Contain`, `Cover`) e recorte para conteúdo rolado. Imagens maiores que o limite da GPU são reduzidas. A aplicação recebe o tamanho da célula em pixels por `View::pixel_metrics_changed` para rasterizar na resolução final.

No Wayland a janela desenha a própria barra de título com as medidas e cores do rats-gtk-theme, para ficar igual às janelas GTK do GNOME; a barra padrão do winit (`sctk-adwaita`) tem tamanhos fixos e não lê o tema. `Options::decorations` escolhe: `Decorations::Auto` (barra rats só no Wayland; no Xorg o Mutter já desenha a moldura com o tema GTK), `System` ou `Rats`.

## Desenvolvimento

Requer Rust 1.92 ou posterior. As dependências rats vêm do GitHub por `git`, fixadas em tag de release ou em `rev` da `main`, então o crate compila isolado e também como dependência Git de outros projetos. Todos os consumidores devem usar a mesma referência para cada biblioteca, senão o Cargo trata as cópias como crates diferentes. Este crate usa `rats-core`, `rats-input`, `rats-runtime`, `rats-terminal`, `rats-theme`, `rats-widgets`.

```sh
cargo test --locked
cargo doc --locked --no-deps
```

Para validar contra um checkout local de uma irmã, use um patch temporário, sem commitá-lo:

```sh
cargo test --config 'patch."https://github.com/Rats-Software-Nest/rats-core".rats-core.path="../rats-core"'
```

O exemplo integrado aceita uma fonte monoespaçada instalada. Use Escape para encerrar em ambos os modos.

```sh
cargo run --locked --example dual -- /caminho/MonaspiceXeNerdFontMono-Regular.otf
cargo run --locked --example dual -- --terminal
cargo run --locked --example raster -- /caminho/MonaspiceXeNerdFontMono-Regular.otf
```

O exemplo `raster` mostra os três modos de ajuste; as setas rolam as imagens. Acrescente `--barra-rats` depois da fonte para ver a barra de título própria também no Xorg.
