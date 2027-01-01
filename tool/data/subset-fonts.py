"""Makes the desktop app's fonts, apps/desktop/assets/fonts/*.ttf.

    pip install fonttools brotli
    python tool/data/subset-fonts.py NotoSansTC[wght].ttf

* Manrope — the web version's subset, with its tabular figures as the only
  ones: the app's text drawing cannot ask a font for a feature, and the style
  sheet asks for tabular-nums everywhere.
* Noto Sans TC — from https://github.com/google/fonts/tree/main/ofl/notosanstc,
  the characters of Big5's first level (those in common use), of the region
  table and of the sources. A browser borrows what its subset lacks from the
  system's fonts; the app has only these.

Both are variable fonts (`wght`) under the SIL Open Font License 1.1.
"""

import pathlib
import sys

from fontTools import subset
from fontTools.ttLib import TTFont

ROOT = pathlib.Path(__file__).resolve().parents[2]
OUT = ROOT / "apps/desktop/assets/fonts"
WEB = ROOT / "packages/core/src"
SYMBOLS = "、。・「」『』（）〔〕【】《》：；，．！？～—…–‧·•／｜＋－＝＜＞％＆＃＊＠×÷±°℃㎞←↑→↓▲▼◆●○★■□⚠›‹»«"


def manrope() -> None:
    font = TTFont(WEB / "assets/fonts/Manrope-subset.woff2")
    gsub = font["GSUB"].table
    records = gsub.FeatureList.FeatureRecord
    tabular = next(r.Feature for r in records if r.FeatureTag == "tnum")
    swap = {}
    for index in tabular.LookupListIndex:
        for table in gsub.LookupList.Lookup[index].SubTable:
            swap.update(getattr(table, "ExtSubTable", table).mapping)
    for table in font["cmap"].tables:
        table.cmap = {code: swap.get(name, name) for code, name in table.cmap.items()}
    font.flavor = None
    font.save(OUT / "Manrope-subset.ttf")


def characters() -> set[str]:
    wanted = {chr(code) for code in range(0x20, 0x7F)} | set(SYMBOLS)
    for high in range(0xA4, 0xC7):
        for low in [*range(0x40, 0x7F), *range(0xA1, 0xFF)]:
            wanted.update(bytes([high, low]).decode("big5", "ignore"))
    sources = [WEB / "data/region.json", *(ROOT / "apps/desktop/src").rglob("*.rs"), *WEB.rglob("*.ts*")]
    for source in sources:
        wanted.update(c for c in source.read_text("utf-8") if ord(c) < 0x1F000)
    return {c for c in wanted if c.isprintable()}


def noto(source: str) -> None:
    options = subset.Options(layout_features=[], hinting=False)
    options.drop_tables += ["GPOS", "GSUB", "GDEF", "vhea", "vmtx", "VORG", "HVAR"]
    font = subset.load_font(source, options)
    subsetter = subset.Subsetter(options)
    subsetter.populate(text="".join(characters()))
    subsetter.subset(font)
    subset.save_font(font, str(OUT / "NotoSansTC-subset.ttf"), options)


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    manrope()
    noto(sys.argv[1])
    for made in sorted(OUT.glob("*.ttf")):
        print(made.name, f"{made.stat().st_size / 1e6:.2f} MB", len(TTFont(made).getBestCmap()), "characters")
