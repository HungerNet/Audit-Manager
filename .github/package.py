"""Builds the .c7s.zip archive that the Calagopus extension manager installs.

Usage: python .github/package.py <version>      e.g. 1.0-alpha.3 or 1.2.0
"""

import re
import sys
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
FILES = ("Metadata.toml", "LICENSE")
DIRECTORIES = ("backend", "frontend", "migrations")
EXCLUDED = {"node_modules", "target", "dist"}


def cargo_version(version: str) -> str:
    """Cargo wants three numbers, so 1.0-alpha.3 becomes 1.0.0-alpha.3."""
    match = re.fullmatch(r"(\d+\.\d+)(\.\d+)?(-[0-9A-Za-z.-]+)?", version)
    if not match:
        sys.exit(f"Version {version!r} cannot be written as a Cargo version.")
    return f"{match[1]}{match[2] or '.0'}{match[3] or ''}"


def main() -> None:
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    version = sys.argv[1]
    manifest, replaced = re.subn(
        r'(?m)^version = "[^"]*"$',
        f'version = "{cargo_version(version)}"',
        (ROOT / "backend/Cargo.toml").read_text(),
        count=1,
    )
    if not replaced:
        sys.exit("backend/Cargo.toml has no version line.")

    archive_path = ROOT / "dist" / f"activity-manager-{version}.c7s.zip"
    archive_path.parent.mkdir(exist_ok=True)
    with zipfile.ZipFile(archive_path, "w", zipfile.ZIP_DEFLATED) as archive:
        for name in FILES:
            archive.write(ROOT / name, name)
        for directory in DIRECTORIES:
            # The panel looks up directories by their own entries, so they are written as well.
            for path in (ROOT / directory, *sorted((ROOT / directory).rglob("*"))):
                name = path.relative_to(ROOT)
                if EXCLUDED.intersection(name.parts):
                    continue
                if path.is_dir():
                    archive.writestr(f"{name.as_posix()}/", "")
                elif name.as_posix() == "backend/Cargo.toml":
                    archive.writestr(name.as_posix(), manifest)
                else:
                    archive.write(path, name.as_posix())

    print(f"Created {archive_path.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
