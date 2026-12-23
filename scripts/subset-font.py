"""Regenerate the bundled GUI font with fonttools 4.65.0."""
import hashlib
from pathlib import Path
import sys
from fontTools import subset
from fontTools.ttLib import TTFont

source = Path(sys.argv[1])
assert hashlib.sha256(source.read_bytes()).hexdigest() == "2c76254f6fc379fddfce0a7e84fb5385bb135d3e399294f6eeb6680d0365b74b"
chars = set(Path("src/gui.rs").read_text(encoding="utf-8"))
for lead in range(0xa1, 0xf8):
    for trail in range(0xa1, 0xff):
        chars.update(bytes((lead, trail)).decode("gb2312", errors="ignore"))
for lo, hi in [(32, 126), (0x2000, 0x206f), (0x3000, 0x30ff), (0xff01, 0xff60)]:
    chars.update(map(chr, range(lo, hi+1)))
font = TTFont(source, recalcTimestamp=False)
options = subset.Options()
options.hinting = False
options.layout_features = []
options.name_IDs = [0, 1, 2, 3, 4, 5, 6, 13, 14]
sub = subset.Subsetter(options=options)
sub.populate(text="".join(sorted(chars)))
sub.subset(font)
for record in font['name'].names:
    if record.nameID in (1, 3, 4, 6):
        record.string = "SquashSansSC-Regular".encode(record.getEncoding())
cff = font["CFF "].cff
cff.fontNames[0] = "SquashSansSC-Regular"
cff.topDictIndex[0].FamilyName = "Squash Sans SC"
cff.topDictIndex[0].FullName = "Squash Sans SC Regular"
font.save("assets/SquashSansSC-Regular.otf")
