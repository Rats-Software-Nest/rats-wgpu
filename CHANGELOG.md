# Histórico

## Não lançado

- Dependências rats (rats-core, rats-input, rats-runtime, rats-terminal, rats-widgets, rats-theme) trocadas de `path = "../…"` por `git` com tag ou `rev` fixo, para o crate resolver como dependência Git. O CI deixa de clonar as irmãs lado a lado.

## 0.1.0

Janela winit, renderização de células pela GPU, dimensionamento por escala, entrada compartilhada e tipografia fornecida pela aplicação. Unicode e ícones dependem da cobertura da fonte. O cursor nativo da interface segue a limitação do renderer upstream.
