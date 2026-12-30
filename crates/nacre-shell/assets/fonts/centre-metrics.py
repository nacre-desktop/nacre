#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-only
"""Centre a font's capitals in its line: `centre-metrics.py FONT.ttf...` (needs fonttools). The line height stays.

They are put 0.02 em below the exact middle: a baseline is cut down to a whole device pixel when text is drawn, which
lifts it by half a pixel on average.
"""

import sys

from fontTools.ttLib import TTFont

for path in sys.argv[1:]:
    font = TTFont(path, recalcTimestamp=False)
    hhea, os2 = font["hhea"], font["OS/2"]
    line = hhea.ascent - hhea.descent
    ascent = (line + os2.sCapHeight) // 2 + font["head"].unitsPerEm // 50
    hhea.ascent = os2.sTypoAscender = ascent
    hhea.descent = os2.sTypoDescender = ascent - line
    font.save(path)
