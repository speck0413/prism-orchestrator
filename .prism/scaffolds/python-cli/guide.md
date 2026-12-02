# python-cli

Package `{{project_snake}}` at the project root (flat layout, standard library only, Python 3.10 or newer; tested with 3.14). Nothing to install: run it from the project root.

- `python3 -m {{project_snake}}` is the real entry point (`{{project_snake}}/__main__.py` calls `cli.main`). `pyproject.toml` also exposes it as the script `{{project_slug}}`.
- `{{project_snake}}/commands/__init__.py` is the registration point: import a command module and add it to `COMMANDS`. A command is one module with `NAME`, `HELP`, `add_arguments(parser)` and `run(args) -> int`.
- `tests/` uses `unittest`; `tests/test_cli.py` runs the real entry point through `subprocess`. Add `tests/test_<command>.py` per command.
- Gates: `python3 -m compileall`, then `python3 -m unittest discover -s tests -t .`.
- Add a third-party dependency only when the standard library cannot do the job; declare it in `pyproject.toml` and as a setup command.
- Documented behaviour (asserted by `tests/test_cli.py`): `version` prints `<name> <version>`; an unknown command is a usage error (argparse "invalid choice", exit 2). A feature that changes this must also change that test.
