# python-library

Package `{{project_snake}}` at the project root (flat layout, standard library only, Python 3.10 or newer; tested with 3.14). Nothing to install.

- `{{project_snake}}/__init__.py` is the registration point and the public API: import a capability's public names from its module and list them in `__all__`. One module per capability.
- `tests/` uses `unittest`; `tests/test_public_api.py` shows the pattern (import the package, call the public API). Add `tests/test_<capability>.py` per capability.
- Gates: `python3 -m compileall`, then `python3 -m unittest discover -s tests -t .`.
- Add a third-party dependency only when the standard library cannot do the job; declare it in `pyproject.toml` and as a setup command.
