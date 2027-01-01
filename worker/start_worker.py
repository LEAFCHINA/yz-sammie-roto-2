#!/usr/bin/env python3
"""Cross-platform CLI entrypoint for the YZ Sammie roto 2 local HTTP daemon."""

from __future__ import annotations

import os
import sys
from pathlib import Path


def _ensure_worker_on_path() -> None:
    worker_dir = str(Path(__file__).resolve().parent)
    if worker_dir not in sys.path:
        sys.path.insert(0, worker_dir)


def main(argv: list[str] | None = None) -> int:
    _ensure_worker_on_path()
    os.environ.setdefault("PYTHONUTF8", "1")
    from sr2_worker.server import main as server_main

    return server_main(argv)


if __name__ == "__main__":
    raise SystemExit(main())
