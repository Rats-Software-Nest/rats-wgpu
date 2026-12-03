# rats-wgpu

Janela winit, renderização de células pela GPU, dimensionamento por escala, entrada compartilhada e tipografia fornecida pela aplicação. Unicode e ícones dependem da cobertura da fonte. O cursor nativo da interface segue a limitação do renderer upstream.

## Desenvolvimento

Requer Rust 1.92 ou posterior. Em um checkout integrado, mantenha os repositórios irmãos no mesmo diretório. Este crate usa `rats-core`, `rats-input`, `rats-runtime`, `rats-terminal`, `rats-theme`, `rats-widgets`.

```sh
cargo test --locked
cargo doc --locked --no-deps
```

O exemplo integrado aceita uma fonte monoespaçada instalada. Use Escape para encerrar em ambos os modos.

```sh
cargo run --locked --example dual -- /caminho/MonaspiceXeNerdFontMono-Regular.otf
cargo run --locked --example dual -- --terminal
```
