"""Build PumpkinEssAuth, collect the reviewed notices and package the matching source."""
import json
from pathlib import Path
import subprocess
from zipfile import ZIP_DEFLATED, ZipFile

ROOT = Path(__file__).resolve().parents[1]
TARGET = "wasm32-wasip3"
TOOLCHAIN = "+1.100.1"


def notices(packages):
    groups = {}

    def add(label, path):
        text = "\n".join(line.rstrip() for line in path.read_text(encoding="utf8").splitlines()).strip()
        groups.setdefault(text, []).append(label)

    for package in packages:
        name, version, license_id = (package[k] for k in ("name", "version", "license"))
        if name == "pumpkin-ess-auth":
            continue
        folder = Path(package["manifest_path"]).parent
        label = f"{name} {version}"
        # Select the MIT option where available. Stop for unfamiliar licenses.
        if name == "fastnbt":
            # Repository root LICENSE at d71c04b2e73d1365c0d677e1f42cf573ccc2b281.
            add(label, ROOT / "tools/licenses" / f"{name}-{version}.txt")
        elif name == "cesu8":
            # The crate ships the copyright header but omits the MIT body.
            add(label, ROOT / "tools/licenses" / f"{name}-{version}.txt")
        elif name == "qrcodegen":
            header = (folder / "src/lib.rs").read_text().split("*/", 1)[0]
            if "Permission is hereby granted" not in header:
                raise ValueError(f"Review {label} header")
            header = "\n".join(line.rstrip() for line in header.splitlines())
            groups.setdefault(header.strip() + "\n */", []).append(label)
        elif license_id == "Apache-2.0 OR BSL-1.0":
            add(label, folder / "LICENSE-BOOST")
        elif license_id in {"Zlib", "BSD-3-Clause"}:
            add(label, folder / "LICENSE")
        elif license_id in {
            "MIT", "MIT OR Apache-2.0", "Apache-2.0 OR MIT", "MIT/Apache-2.0",
            "Unlicense OR MIT", "Unlicense/MIT", "Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT",
            "(MIT OR Apache-2.0) AND Unicode-3.0",
        }:
            mit = folder / "LICENSE-MIT"
            add(label, mit if mit.exists() else folder / "LICENSE")
        else:
            raise ValueError(f"Review {label} license: {license_id}")
        if "Unicode-3.0" in license_id:
            add(label + " (Unicode data)", folder / "LICENSE-UNICODE")
        if name == "pumpkin-plugin-api":
            wit = folder.parent / "pumpkin-plugin-wit"
            add(f"Pumpkin WIT interfaces bundled with {label}", wit / "LICENSE-MIT")
            add("Microsoft contributions to Pumpkin WIT", wit / "LICENSE-MIT-MICROSOFT")
        if name == "tracing-core":
            add(label + " (spin)", folder / "src/spin/LICENSE")

    header = """PumpkinEssAuth third-party notices

These notices cover the locked wasm32-wasip3 dependency graph, including
build tools. The MIT option is used where offered. Identical texts are grouped.
The release archive includes the Rust standard library notices under rust/."""
    sections = ["\n".join(labels) + "\n\n" + text for text, labels in groups.items()]
    return ("\n\n" + "-" * 72 + "\n\n").join([header, *sections]) + "\n"


def main():
    cargo = ["cargo", TOOLCHAIN]
    subprocess.run([*cargo, "build", "--release", "--locked", "--target", TARGET],
                   cwd=ROOT, check=True)
    metadata = json.loads(subprocess.check_output(
        [*cargo, "metadata", "--locked", "--format-version", "1", "--filter-platform", TARGET],
        cwd=ROOT))
    notice = ROOT / "THIRD_PARTY_NOTICES.txt"
    notice.write_text(notices(metadata["packages"]), encoding="utf8")
    sysroot = subprocess.check_output(["rustc", TOOLCHAIN, "--print", "sysroot"], text=True).strip()
    rust = Path(sysroot) / "share/doc/rust"
    out = Path(metadata["target_directory"]) / TARGET / "release"
    with ZipFile(out / "pumpkin_ess_auth.zip", "w", ZIP_DEFLATED) as archive:
        archive.write(out / "pumpkin_ess_auth.wasm", "pumpkin_ess_auth.wasm")
        archive.write(ROOT / "LICENSE", "LICENSE")
        archive.write(notice, notice.name)
        archive.write(rust / "COPYRIGHT-library.html", "rust/COPYRIGHT-library.html")
        for path in sorted((rust / "licenses").glob("*.txt")):
            archive.write(path, "rust/licenses/" + path.name)
        readme = (ROOT / "README.md").read_text(encoding="utf8")
        build = readme.split("## Build from source", 1)[1].split("## License", 1)[0]
        archive.writestr("source/README.md", "## Build from source" + build)
        for pattern in ("LICENSE", "Cargo.toml", "Cargo.lock", "tools/package.py",
                        "src/**/*.rs", "src/common-passwords.txt", "config.example.toml",
                        "tools/licenses/*.txt", "locales/en_US.toml"):
            for path in sorted(ROOT.glob(pattern)):
                archive.write(path, "source/" + path.relative_to(ROOT).as_posix())
    print(archive.filename)


if __name__ == "__main__":
    main()
