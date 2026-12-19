# Contribuição e validação

Envie mudanças por PR para `develop`. Confira a formatação, o Clippy, os
testes com o lockfile e a documentação antes de pedir revisão.

```sh
cargo fmt --check
cargo clippy --locked --all-targets --all-features --jobs 5 -- -D warnings
cargo test --locked --all-features --jobs 5
cargo doc --locked --all-features --no-deps --jobs 5
python -m pip install -r docs/requirements.txt
sphinx-build -W --keep-going -n -b html docs docs/_build/html
```

Consulte o manifesto e o README do repositório para as condições de publicação.
