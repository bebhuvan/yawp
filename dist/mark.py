#!/usr/bin/env python3
"""Draws yawp's mark, one inked loop, into every icon file that carries it, and
the two signs its buttons wear: a microphone to start and a square to stop.

Run it from anywhere after changing a shape: `python3 dist/mark.py`. It needs
nothing beyond Python's standard library. DECISIONS.md D55 says why a loop.
"""

from math import hypot
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DRAWABLE = ROOT / "android/app/src/main/res/drawable"
INK, YELLOW, SOFT = "#1f1c15", "#ffd04a", "#ffe88f"
NOTE = "Drawn by dist/mark.py (DECISIONS.md D55, D56); change it there."

# The pen's path on a 100-unit square, as three joined curves.
CURVES = [
    ((9, 71), (32, 72), (68, 63), (68, 35)),
    ((68, 35), (68, 17), (47, 17), (44.5, 36)),
    ((44.5, 36), (41, 62), (62, 74), (92, 60)),
]


def along(curve, steps=30):
    for step in range(steps + 1):
        t = step / steps
        weights = ((1 - t) ** 3, 3 * (1 - t) ** 2 * t, 3 * (1 - t) * t * t, t**3)
        yield tuple(sum(w * p[axis] for w, p in zip(weights, curve)) for axis in (0, 1))


def outline(nib, size=100.0, scale=1.0, move=(0.0, 0.0)):
    """The inked loop as one closed path: heavier going down, lighter going up."""
    points = []
    for curve in CURVES:
        points += list(along(curve))[1 if points else 0 :]
    # Centred on the square, then scaled about its middle.
    left, right = min(p[0] for p in points), max(p[0] for p in points)
    top, bottom = min(p[1] for p in points), max(p[1] for p in points)
    middle = ((left + right) / 2, (top + bottom) / 2)
    unit = size / 100 * scale
    points = [
        (size / 2 + move[0] + (x - middle[0]) * unit, size / 2 + move[1] + (y - middle[1]) * unit)
        for x, y in points
    ]
    nib *= unit
    above, below, half = [], [], None
    for index, (x, y) in enumerate(points):
        before, after = points[max(0, index - 1)], points[min(len(points) - 1, index + 1)]
        dx, dy = after[0] - before[0], after[1] - before[1]
        length = hypot(dx, dy)
        wanted = nib * (0.8 + 0.3 * dy / length) / 2
        half = wanted if half is None else half + (wanted - half) * 0.3
        above.append((x - dy / length * half, y + dx / length * half))
        below.append((x + dy / length * half, y - dx / length * half))
    below.reverse()

    def line(corners):
        return " L".join(f"{x:.2f},{y:.2f}" for x, y in corners)

    def cap(start, end):
        radius = hypot(start[0] - end[0], start[1] - end[1]) / 2
        return f" A{radius:.2f},{radius:.2f} 0 0 0 {end[0]:.2f},{end[1]:.2f} L"

    return (
        f"M{line(above)}{cap(above[-1], below[0])}{line(below[1:])}"
        f"{cap(below[-1], above[0]).removesuffix(' L')} Z"
    )


def tile(size, exponent=5.0, steps=120):
    """A square with continuously rounded corners."""
    from math import cos, pi, sin

    def corner(value):
        return (abs(value) ** (2 / exponent)) * (1 if value >= 0 else -1)

    middle = size / 2
    corners = (
        (middle + middle * corner(cos(a)), middle + middle * corner(sin(a)))
        for a in (2 * pi * step / steps for step in range(steps))
    )
    return "M" + " L".join(f"{x:.2f},{y:.2f}" for x, y in corners) + " Z"


def microphone(size):
    """A round-ended microphone in one pen width: body, cradle and stem."""
    unit = size / 24

    def capsule(x, top, bottom, width):
        r = width / 2
        return (
            f"M{(x - r) * unit:.2f},{(top + r) * unit:.2f} V{(bottom - r) * unit:.2f} "
            f"A{r * unit:.2f},{r * unit:.2f} 0 0 0 {(x + r) * unit:.2f},{(bottom - r) * unit:.2f} "
            f"V{(top + r) * unit:.2f} "
            f"A{r * unit:.2f},{r * unit:.2f} 0 0 0 {(x - r) * unit:.2f},{(top + r) * unit:.2f} Z"
        )

    nib, radius, level = 2.0, 6.9, 10.8
    outer, inner, tip = radius + nib / 2, radius - nib / 2, nib / 2 * unit
    cradle = (
        f"M{(12 - outer) * unit:.2f},{level * unit:.2f} "
        f"A{outer * unit:.2f},{outer * unit:.2f} 0 0 0 {(12 + outer) * unit:.2f},{level * unit:.2f} "
        f"A{tip:.2f},{tip:.2f} 0 0 0 {(12 + inner) * unit:.2f},{level * unit:.2f} "
        f"A{inner * unit:.2f},{inner * unit:.2f} 0 0 1 {(12 - inner) * unit:.2f},{level * unit:.2f} "
        f"A{tip:.2f},{tip:.2f} 0 0 0 {(12 - outer) * unit:.2f},{level * unit:.2f} Z"
    )
    return f"{capsule(12, 1.6, 14.2, 7)} {cradle} {capsule(12, 16.8, 22.4, nib)}"


def svg(size, *paths):
    drawn = "\n".join(f'<path d="{path}" fill="{fill}"{extra}/>' for path, fill, extra in paths)
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {size} {size}" '
        f'width="{size}" height="{size}">\n<!-- {NOTE} -->\n{drawn}\n</svg>\n'
    )


def leaning(vector_file, scale=1.0):
    """The same drawing not quite straight, as if drawn by hand."""
    return vector_file.replace(
        "<path",
        '<group android:pivotX="12" android:pivotY="12" android:rotation="-7"\n'
        f'        android:scaleX="{scale}" android:scaleY="{scale}">\n    <path',
        1,
    ).replace('Z" />', 'Z" />\n    </group>')


def vector(size, path, fill):
    return f"""<?xml version="1.0" encoding="utf-8"?>
<!-- {NOTE} -->
<vector xmlns:android="http://schemas.android.com/apk/res/android"
    android:width="{size}dp"
    android:height="{size}dp"
    android:viewportWidth="{size}"
    android:viewportHeight="{size}">
    <path
        android:fillColor="{fill}"
        android:pathData="{path}" />
</vector>
"""


def main():
    files = {
        ROOT / "dist/io.github.bebhuvan.Yawp.svg": svg(
            128,
            (tile(116), YELLOW, ' transform="translate(6 6)"'),
            (outline(12, 128, 0.86), INK, ""),
        ),
        ROOT / "linux/src/ui/icons/yawp-mic-symbolic.svg": svg(
            16, (microphone(16), INK, ' transform="rotate(-7 8 8)"')
        ),
        # A square not quite straight, as if drawn by hand.
        ROOT / "linux/src/ui/icons/yawp-stop-symbolic.svg": svg(
            16, (tile(10, 4.0), INK, ' transform="translate(3 3) rotate(-7 5 5)"')
        ),
        # Android crops an adaptive icon to its middle 72 of 108 units.
        DRAWABLE / "ic_launcher_foreground.xml": vector(108, outline(12, 108, 0.56), INK),
        DRAWABLE / "ic_launcher_monochrome.xml": vector(108, outline(12, 108, 0.56), "#ff000000"),
        DRAWABLE / "ic_yawp_mark.xml": vector(24, outline(13, 24, 0.98), INK),
        DRAWABLE / "ic_speak.xml": leaning(vector(24, microphone(24), INK)),
        DRAWABLE / "ic_stop.xml": leaning(vector(24, tile(24, 4.0), INK), 0.75),
    }
    for path, content in files.items():
        path.write_text(content, encoding="utf-8")
        print(path.relative_to(ROOT))


if __name__ == "__main__":
    main()
