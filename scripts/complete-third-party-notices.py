"""Preserve combined native notices that cargo-about splits by SPDX text."""

from html import escape
import json
from pathlib import Path
import sys


def main(generated: Path, metadata: Path, output: Path) -> None:
    document = generated.read_text(encoding="utf-8")
    packages = json.loads(metadata.read_text(encoding="utf-8"))["packages"]
    # AWS-LC's combined LICENSE also contains upstream copyright notices that
    # are not reproduced in cargo-about's individual SPDX license sections.
    for package in sorted(packages, key=lambda package: package["id"]):
        name, version = package["name"], package["version"]
        if name != "aws-lc-sys" or f"<li>{name} {version}</li>" not in document:
            continue
        license_text = Path(package["manifest_path"]).with_name("LICENSE").read_text(encoding="utf-8")
        if not license_text.strip():
            raise ValueError(f"Empty {name} {version} LICENSE")
        document += f"<section>\n<h2>{name} {version} combined notice</h2>\n<pre>{escape(license_text)}</pre>\n</section>\n"
    output.write_text(document + "</html>\n", encoding="utf-8")


if __name__ == "__main__":
    main(*(Path(arg) for arg in sys.argv[1:]))
