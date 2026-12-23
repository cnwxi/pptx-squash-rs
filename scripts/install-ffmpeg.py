"""Install one verified prerelease asset next to the app executables."""
import hashlib
from pathlib import Path
import sys

expected = {}
for line in Path("scripts/ffmpeg.sha256").read_text().splitlines():
    sha, name = line.split()
    expected[name] = sha
name = sys.argv[1]
asset = Path("target") / name
if name not in expected or hashlib.sha256(asset.read_bytes()).hexdigest() != expected[name]:
    raise SystemExit(f"Unrecognized FFmpeg asset or checksum mismatch: {name}")
dest = Path("target/release") / ("ffmpeg.exe" if name.endswith(".exe") else "ffmpeg")
dest.parent.mkdir(exist_ok=True)
asset.replace(dest)
dest.chmod(0o755)
