#!/usr/bin/env python3
"""Adds the native libraries and classes.dex to an aapt2-linked APK.

Usage: add_to_apk.py APK STAGE_DIR

Libraries are stored uncompressed so Android can map them straight from
the APK (zipalign then page-aligns them); the dex is compressed.
"""

import sys
import zipfile
from pathlib import Path


def main() -> None:
    apk, stage = Path(sys.argv[1]), Path(sys.argv[2])
    with zipfile.ZipFile(apk, "a") as archive:
        for lib in sorted((stage / "lib").rglob("*.so")):
            name = lib.relative_to(stage).as_posix()
            archive.write(lib, name, compress_type=zipfile.ZIP_STORED)
        for dex in sorted((stage / "dex").glob("*.dex")):
            archive.write(dex, dex.name, compress_type=zipfile.ZIP_DEFLATED)


if __name__ == "__main__":
    main()
