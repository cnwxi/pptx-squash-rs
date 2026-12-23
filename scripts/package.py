"""Assemble the native package after the release build and verify its media helper."""
import json
import os
from pathlib import Path
import plistlib
import shutil
import subprocess
import sys
import tempfile
import zipfile

PLATFORM = sys.argv[1]
WINDOWS = PLATFORM.startswith("windows")
MAC = PLATFORM.startswith("macos")
EXT = ".exe" if WINDOWS else ""
RELEASE = Path("target/release")
VERSION = json.loads(subprocess.check_output([
    "cargo", "metadata", "--no-deps", "--locked", "--format-version", "1"
]))["packages"][0]["version"]
NAME = f"pptx-squash-{VERSION}-{PLATFORM}"


def notices(out):
    """Collect the license files shipped by the actual target's Rust dependencies."""
    host = subprocess.check_output(["rustc", "-vV"], text=True).split("host: ")[1].splitlines()[0]
    packages = subprocess.check_output([
        "cargo", "tree", "--locked", "--features", "gui", "--target", host,
        "-e", "normal", "--prefix", "none", "--format", "{p}|{l}"], text=True)
    active = {line.split(" (")[0].split("|")[0] for line in packages.splitlines()}
    meta = json.loads(subprocess.check_output([
        "cargo", "metadata", "--locked", "--features", "gui", "--format-version", "1",
        "--filter-platform", host]))
    with (out / "DEPENDENCIES.txt").open("w", encoding="utf-8") as index:
        for p in meta["packages"]:
            name = p["name"]
            key = f"{name} v{p['version']}"
            if key not in active or not p["source"]:
                continue
            print(key, p["license"], file=index)
            root = Path(p["manifest_path"]).parent
            files = [f for f in root.iterdir() if f.is_file() and
                     f.name.lower().startswith(("license", "licence", "copying", "notice", "copyright", "unlicense"))]
            if name == "epaint_default_fonts":
                files.extend((root / "fonts").glob("*.txt"))
            if files:
                folder = out / "licenses" / "crates" / key.replace(" ", "-")
                folder.mkdir(parents=True)
                for f in files:
                    shutil.copyfile(f, folder / f.name)
            elif name.startswith(("objc","block2","dispatch2")):
                print("  See licenses/gui/objc2.txt", file=index)
            elif name.startswith(("egui","epaint","eframe","ecolor","emath")):
                print("  See licenses/gui/egui.txt", file=index)
            elif name in ("profiling", "dispatch"):
                print(f"  See licenses/gui/{name}.txt", file=index)
            elif name in ("accesskit", "constify"):
                print("  Apache-2.0, see licenses/rust/LICENSE-APACHE", file=index)
            elif name == "clipboard-win":
                print("  See the Boost Software License in error-code's LICENSE", file=index)
            else:
                raise ValueError(f"No packaged license for {key}")


def smoke_test(folder):
    cli = folder / ("pptx-squash" + EXT)
    actual = subprocess.check_output([cli, "--version"], text=True).strip()
    if actual != "pptx-squash " + VERSION:
        raise RuntimeError(f"Version mismatch: {actual} != {VERSION}")
    # Exercise the installed CLI with no system ffmpeg on PATH.
    with tempfile.TemporaryDirectory() as d:
        src = Path(d) / "input.pptx"
        dst = Path(d) / "output.pptx"
        rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
        pkg = "http://schemas.openxmlformats.org/package/2006/relationships"
        with zipfile.ZipFile(src, "w") as z:
            z.writestr("[Content_Types].xml", '''<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
            <Override PartName="/ppt/presentation.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"/></Types>''')
            z.writestr("_rels/.rels", f'<Relationships xmlns="{pkg}"><Relationship Id="p" Type="{rel}/officeDocument" Target="ppt/presentation.xml"/></Relationships>')
            z.writestr("ppt/presentation.xml", "<presentation/>")
            z.writestr("ppt/slides/_rels/slide1.xml.rels", f'<Relationships xmlns="{pkg}"><Relationship Id="v" Type="{rel}/video" Target="../media/v.mp4"/></Relationships>')
            z.writestr("ppt/slides/slide1.xml", f'''<p:sld xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="{rel}">
            <p:pic><p:nvPicPr><p:nvPr><a:videoFile r:link="v"/></p:nvPr></p:nvPicPr></p:pic></p:sld>''')
            z.write("tests/data/red-blue.mp4", "ppt/media/v.mp4")
        subprocess.run([folder / ("pptx-squash" + EXT), src, dst], check=True,
                       env={**os.environ, "PATH": ""})
        with zipfile.ZipFile(dst) as z:
            assert "ppt/media/v.mp4" not in z.namelist()
            assert z.read("ppt/media/poster1.jpg").startswith(b"\xff\xd8")


def package(root):
    folder = root
    if MAC:
        app = root / "PPTX Squash.app"
        folder = app / "Contents/MacOS"
        folder.mkdir(parents=True)
        info = dict(CFBundleName="PPTX Squash", CFBundleExecutable="pptx-squash-gui",
                    CFBundleIdentifier="io.github.cnwxi.pptx-squash", CFBundlePackageType="APPL",
                    CFBundleShortVersionString=VERSION, CFBundleVersion=VERSION,
                    NSHighResolutionCapable=True, LSMinimumSystemVersion="12.0")
        (folder.parent / "Info.plist").write_bytes(plistlib.dumps(info))
    for program in ("pptx-squash", "pptx-squash-gui", "ffmpeg"):
        dest = folder / (program + EXT)
        shutil.copyfile(RELEASE / dest.name, dest)
        dest.chmod(0o755)
    if MAC:
        subprocess.run(["codesign", "--force", "--deep", "--sign", "-", app], check=True)
        subprocess.run(["codesign", "--verify", "--deep", "--strict", app], check=True)
    for filename in ("LICENSE", "README.md", "THIRD_PARTY_NOTICES.txt"):
        shutil.copyfile(filename, root / filename)
    shutil.copytree("licenses", root / "licenses")
    (root / "docs").mkdir()
    shutil.copyfile("docs/gui.png", root / "docs/gui.png")
    shutil.copyfile("scripts/build-ffmpeg.sh", root / "licenses/ffmpeg/build-ffmpeg.sh")
    notices(root)
    smoke_test(folder)
    kind = "gztar" if PLATFORM.startswith("linux") else "zip"
    print(shutil.make_archive(str(RELEASE / NAME), kind, root.parent, root.name))


with tempfile.TemporaryDirectory() as temp:
    root = Path(temp) / NAME
    root.mkdir()
    package(root)
