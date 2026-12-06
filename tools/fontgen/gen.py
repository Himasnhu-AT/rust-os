#!/usr/bin/env python3
"""Bakes the anti-aliased glyph atlases embedded by libs/gfx (libs/gfx/fonts/*.fgf).

This is developer tooling: nothing here runs in the OS build, and the OS has no font parser and no
rasteriser at run time. The kernel and the host tests only read the baked coverage bitmaps, with
integer arithmetic, so a glyph is the same bit pattern on every machine.

Inputs (SIL Open Font License 1.1, see NOTICE and libs/gfx/fonts/OFL-*.txt), the variable TTFs from the
google/fonts repository, at the commits and with the checksums the committed atlases were built from:
  Inter            ofl/inter/Inter[opsz,wght].ttf           google/fonts dbfdcd6cf817c18d0ea706577a40d9c490f2d821
                   sha256 29160a80ff49ddcab2c97711247e08b1fab27a484a329ce8b813d820dc559031
  JetBrains Mono   ofl/jetbrainsmono/JetBrainsMono[wght].ttf  google/fonts 5b2a790a0441798066e4271b1052c4aa2237eeee
                   sha256 48715a42ec242c21e9f02692891e147d022299a52e48d5e413e1a942193ffeda
(the commits are the latest ones touching each directory when the atlases were built; fetch with
https://raw.githubusercontent.com/google/fonts/<commit>/<path>). Built with Python 3, Pillow 12.3.0
(FreeType 2.14.3) and fontTools 4.65.0; other versions may shift a few coverage values, which changes
the pinned desktop checksum (libs/deskui/src/scene.rs) and means re-pinning it.

Usage: gen.py INTER.ttf JETBRAINSMONO.ttf OUT_DIR

Blob format "FGF1" (little endian), parsed and validated by libs/gfx/src/font.rs:
  header (22 bytes): magic[4]="FGF1", u16 px_size, u8 phases, u8 mono_cell (0 = proportional),
      i16 ascent, i16 descent, u16 line_height, u16 glyph_count, u32 bitmap_bytes, u16 reserved
  glyph table (sorted by code point), per glyph: u32 cp, u16 advance (1/64 px), then per phase:
      i8 left, i8 top (rows above the baseline), u8 w, u8 h, u32 bitmap offset
  bitmaps: w*h bytes of coverage 0..=255, row major.
Phase p draws the glyph shifted right by p/phases of a pixel, so text at fractional pen positions
keeps even spacing without kerning.
"""
import io, struct, sys
from fontTools.ttLib import TTFont
from fontTools.varLib import instancer
from PIL import Image, ImageFont

SS = 8  # supersampling factor, a multiple of every phase count
GAMMA = 0.80  # coverage boost: light text on dark backgrounds otherwise looks thin

ASCII = list(range(0x20, 0x7F))
LATIN1 = list(range(0xA0, 0x100))
EXTRA = [0x2013, 0x2014, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2026, 0x2190, 0x2191, 0x2192, 0x2193,
         0x2713, 0x00D7, 0x2212, 0x25CF, 0x25B6]


def instance(path, **axes):
    f = TTFont(path)
    inst = instancer.instantiateVariableFont(f, axes)
    buf = io.BytesIO()
    inst.save(buf)
    buf.seek(0)
    return buf, TTFont(io.BytesIO(buf.getvalue()))


def bake(path, axes, px, phases, cps, mono_cell=0, line_height=None):
    buf, tt = instance(path, **axes)
    # Glyphs are rendered at SS times the size and box-filtered down: that keeps the outlines unhinted
    # (FreeType would snap stems to whole pixels, which spoils fractional pen positions) and gives
    # exact sub-pixel phases.
    pil = ImageFont.truetype(buf, px * SS, layout_engine=ImageFont.Layout.BASIC)
    upem = tt["head"].unitsPerEm
    cmap = tt.getBestCmap()
    hmtx = tt["hmtx"]
    asc, desc = (v // SS for v in pil.getmetrics())  # whole pixels at the target size
    glyphs = []
    bitmaps = bytearray()
    for cp in sorted(set(cps)):  # the reader binary-searches, so the table must be sorted
        name = cmap.get(cp)
        if name is None:
            continue  # absent in the font: the renderer shows its visible fallback box
        adv = hmtx[name][0] * px / upem
        if mono_cell:
            adv = mono_cell
        entry = [cp, round(adv * 64)]
        for ph in range(phases):
            mask, off = pil.getmask2(chr(cp), "L", anchor="ls")
            w, h = mask.size
            im = None
            ox = oy = 0
            if w * h:
                src = Image.frombytes("L", (w, h), bytes(mask))
                # place on a canvas whose origin (the pen position, baseline) is a whole pixel, shifted
                # right by this phase, then reduce SS x SS samples to one pixel
                cw, ch = (w + 4 * px * SS) // SS * SS + SS * 8, px * SS * 4
                org_x, org_y = SS * 2 * px, SS * px * 2
                canvas = Image.new("L", (cw + org_x, ch + org_y), 0)
                canvas.paste(src, (org_x + off[0] + ph * SS // phases, org_y + off[1]))
                small = canvas.resize((canvas.width // SS, canvas.height // SS), Image.BOX)
                bb = small.getbbox()
                if bb is not None:
                    im = small.crop(bb)
                    ox = bb[0] - org_x // SS
                    oy = bb[1] - org_y // SS
            if im is None:
                entry += [0, 0, 0, 0, len(bitmaps)]
                continue
            w, h = im.size
            data = bytes(round(255 * (v / 255) ** GAMMA) for v in im.tobytes())
            assert -128 <= ox < 128 and -128 <= oy < 128 and w < 256 and h < 256, (cp, ox, oy, w, h)
            entry += [ox, -oy, w, h, len(bitmaps)]
            bitmaps += data
        glyphs.append(entry)
    lh = line_height or (asc + desc)
    out = bytearray(b"FGF1")
    out += struct.pack("<HBBhhHHIH", px, phases, mono_cell, asc, desc, lh, len(glyphs), len(bitmaps), 0)
    for e in glyphs:
        out += struct.pack("<IH", e[0], e[1])
        for ph in range(phases):
            l, t, w, h, o = e[2 + ph * 5: 7 + ph * 5]
            out += struct.pack("<bbBBI", l, t, w, h, o)
    out += bitmaps
    return bytes(out), len(glyphs)


POINTER = [(0, 0), (0, 16.5), (3.9, 12.9), (6.8, 19.6), (9.6, 18.4), (6.8, 11.9), (12, 11.9)]
PAD = 4  # transparent border so the soft shadow and the outline fit; also the hot spot offset


def pointer(k=1):
    """The arrow cursor: three coverage channels (drop shadow, outline, fill), 8x supersampled.
    `k` is the UI scale: 2 draws the same arrow at native resolution for 2x screens.

    Blob "FGP1": magic[4], u8 w, u8 h, u8 hot_x, u8 hot_y, then w*h*3 bytes (shadow, outline, fill).
    """
    from PIL import ImageDraw, ImageFilter
    ss, w, h = 8, 24 * k, 32 * k
    pad = PAD * k
    pts = [((x * k + pad) * ss, (y * k + pad) * ss) for x, y in POINTER]

    def poly(width=0):
        im = Image.new("L", (w * ss, h * ss), 0)
        d = ImageDraw.Draw(im)
        d.polygon(pts, fill=255)
        if width:  # the outline: every edge stroked, centred on the edge, so it also grows outwards
            d.line(pts + [pts[0]], fill=255, width=width, joint="curve")
        return im

    down = lambda im: im.resize((w, h), Image.BOX)
    outline = down(poly(width=2 * k * ss))
    fill = down(poly())
    shadow = Image.new("L", (w, h), 0)
    shadow.paste(outline, (k, 2 * k))
    shadow = shadow.filter(ImageFilter.GaussianBlur(1.4 * k)).point(lambda v: v * 6 // 10)
    out = bytearray(b"FGP1" + bytes([w, h, pad, pad]))
    for i in range(w * h):
        out += bytes([shadow.tobytes()[i], outline.tobytes()[i], fill.tobytes()[i]])
    return bytes(out)


def main():
    inter, jbm, outdir = sys.argv[1:4]
    jobs = [
        ("ui-13.fgf", inter, {"wght": 400, "opsz": 14}, 13, 4, ASCII + LATIN1 + EXTRA, 0, 16),
        ("ui-13-semibold.fgf", inter, {"wght": 600, "opsz": 14}, 13, 4, ASCII + LATIN1 + EXTRA, 0, 16),
        ("ui-11.fgf", inter, {"wght": 500, "opsz": 14}, 11, 4, ASCII + LATIN1, 0, 14),
        ("ui-24-semibold.fgf", inter, {"wght": 600, "opsz": 24}, 24, 1, ASCII + LATIN1, 0, 32),
        ("mono-13.fgf", jbm, {"wght": 400}, 13, 1, ASCII + LATIN1 + EXTRA, 8, 17),
        # native 2x set for HiDPI screens: the same design (same optical size axis value as the 1x font, so
        # logical text widths match) at twice the pixel size and line height, two sub-pixel phases
        # (a half logical pixel is a whole device pixel, so more phases would add nothing visible)
        ("ui-26.fgf", inter, {"wght": 400, "opsz": 14}, 26, 2, ASCII + LATIN1 + EXTRA, 0, 32),
        ("ui-26-semibold.fgf", inter, {"wght": 600, "opsz": 14}, 26, 2, ASCII + LATIN1 + EXTRA, 0, 32),
        ("ui-22.fgf", inter, {"wght": 500, "opsz": 14}, 22, 2, ASCII + LATIN1, 0, 28),
        ("ui-48-semibold.fgf", inter, {"wght": 600, "opsz": 24}, 48, 1, ASCII + LATIN1, 0, 64),
        ("mono-26.fgf", jbm, {"wght": 400}, 26, 1, ASCII + LATIN1 + EXTRA, 16, 34),
    ]
    for name, path, axes, px, phases, cps, cell, lh in jobs:
        blob, n = bake(path, axes, px, phases, cps, cell, lh)
        with open(f"{outdir}/{name}", "wb") as f:
            f.write(blob)
        print(f"{name}: {n} glyphs, {len(blob)} bytes")
    with open(f"{outdir}/pointer.fgp", "wb") as f:
        f.write(pointer())
    with open(f"{outdir}/pointer-2x.fgp", "wb") as f:
        f.write(pointer(2))


if __name__ == "__main__":
    main()
