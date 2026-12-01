"""`version`: print the version."""

import argparse

from .. import __version__

NAME = "version"
HELP = "Print the version"


def add_arguments(parser: argparse.ArgumentParser) -> None:
    pass


def run(args: argparse.Namespace) -> int:
    print(f"{{project_slug}} {__version__}")
    return 0
