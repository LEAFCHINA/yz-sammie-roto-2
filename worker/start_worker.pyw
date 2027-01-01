"""Windowless Windows entrypoint for the YZ Sammie roto 2 local HTTP daemon."""

from __future__ import annotations

import io
import os
import sys
from pathlib import Path


def _redirect_missing_streams() -> None:
    # pythonw.exe starts with stdout/stderr set to None; guard print/logging calls.
    if sys.stdout is None:
        sys.stdout = io.StringIO()
    if sys.stderr is None:
        sys.stderr = io.StringIO()


def main(argv: list[str] | None = None) -> int:
    _redirect_missing_streams()
    worker_dir = str(Path(__file__).resolve().parent)
    if worker_dir not in sys.path:
        sys.path.insert(0, worker_dir)
    os.environ.setdefault("PYTHONUTF8", "1")
    from sr2_worker.server import main as server_main

    return server_main(argv)


if __name__ == "__main__":
    raise SystemExit(main())
