"""Configuração da documentação do rats-wgpu."""

from pathlib import Path
import tomllib

with (Path(__file__).resolve().parent.parent / "Cargo.toml").open("rb") as manifest:
    release = tomllib.load(manifest)["package"]["version"]

project = "rats-wgpu"
language = "pt_BR"
extensions = ["myst_parser"]
exclude_patterns = ["_build"]
templates_path = ["_templates"]
html_theme = "alabaster"
html_static_path = ["_static"]
html_css_files = ["rats.css"]
