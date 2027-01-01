#!/usr/bin/env python3
"""OpenSkydive drawing overlay for Linux (GTK4 + cairo).

Reads a JSON snapshot written by the Rust client (default
~/.openskydive/draw.json) and paints its drawings on a transparent,
click-through, fullscreen window. Spawned on demand by the client; exits
after a few minutes with nothing to show (the client respawns it).

Usage: draw_overlay.py [draw.json]
"""
import json
import os
import sys
import time

import gi

gi.require_version("Gtk", "4.0")
gi.require_version("Gdk", "4.0")
from gi.repository import Gdk, Gio, GLib, Gtk  # noqa: E402
import cairo  # noqa: E402

try:
    gi.require_version("Pango", "1.0")
    gi.require_version("PangoCairo", "1.0")
    from gi.repository import Pango, PangoCairo  # noqa: E402
except Exception:  # pragma: no cover - pango is present on the target image
    Pango = None
    PangoCairo = None

COLORS = {
    "red": 0xFF3B30,
    "orange": 0xFF9500,
    "yellow": 0xFFCC00,
    "green": 0x34C759,
    "mint": 0x00C7BE,
    "teal": 0x30B0C7,
    "cyan": 0x32ADE6,
    "blue": 0x007AFF,
    "indigo": 0x5856D6,
    "purple": 0xAF52DE,
    "pink": 0xFF2D55,
    "brown": 0xA2845E,
    "gray": 0x8E8E93,
    "white": 0xFFFFFF,
    "black": 0x000000,
}
DEFAULT_COLOR = (1.0, 0.584, 0.0, 1.0)  # orange


def parse_color(value):
    if not value:
        return DEFAULT_COLOR
    s = str(value).strip().lower()
    if s in COLORS:
        v = COLORS[s]
        return ((v >> 16) & 0xFF) / 255.0, ((v >> 8) & 0xFF) / 255.0, (v & 0xFF) / 255.0, 1.0
    if s.startswith("#"):
        h = s[1:]
        try:
            if len(h) == 6:
                return int(h[0:2], 16) / 255.0, int(h[2:4], 16) / 255.0, int(h[4:6], 16) / 255.0, 1.0
            if len(h) == 8:
                a = max(int(h[6:8], 16), 0x40) / 255.0
                return int(h[0:2], 16) / 255.0, int(h[2:4], 16) / 255.0, int(h[4:6], 16) / 255.0, a
        except ValueError:
            pass
    return DEFAULT_COLOR


def rounded_rect(cr, x, y, w, h, r):
    r = max(0.0, min(r, w / 2.0, h / 2.0))
    cr.new_sub_path()
    cr.arc(x + w - r, y + r, r, -1.57079632679, 0)
    cr.arc(x + w - r, y + h - r, r, 0, 1.57079632679)
    cr.arc(x + r, y + h - r, r, 1.57079632679, 3.14159265359)
    cr.arc(x + r, y + r, r, 3.14159265359, 4.71238898038)
    cr.close_path()


def make_layout(cr, text, size, max_width=None, bold=False):
    layout = PangoCairo.create_layout(cr)
    desc = Pango.FontDescription.from_string("Sans Bold" if bold else "Sans")
    desc.set_absolute_size(size * Pango.SCALE)
    layout.set_font_description(desc)
    if max_width:
        layout.set_width(int(max_width * Pango.SCALE))
        layout.set_wrap(Pango.WrapMode.WORD_CHAR)
    layout.set_text(str(text), -1)
    return layout


def text_size(cr, text, size, max_width=None, bold=False):
    if Pango is None or PangoCairo is None:
        return max(12.0, len(str(text)) * size * 0.55), size * 1.4
    layout = make_layout(cr, text, size, max_width, bold)
    w, h = layout.get_pixel_size()
    return float(w), float(h)


def show_text(cr, text, x, y, size=14, color=(1, 1, 1, 1), max_width=None, bold=False):
    if Pango is None or PangoCairo is None:
        return
    layout = make_layout(cr, text, size, max_width, bold)
    cr.save()
    cr.set_source_rgba(*color)
    cr.move_to(x, y)
    PangoCairo.show_layout(cr, layout)
    cr.restore()


def fill_pill(cr, text, x, y, size=14, color=(1.0, 0.584, 0.0, 1.0), max_width=None, bold=False):
    """Text in a dark rounded pill; returns (w, h)."""
    tw, th = text_size(cr, text, size, max_width, bold)
    pad_x, pad_y = 9.0, 5.0
    w, h = tw + 2 * pad_x, th + 2 * pad_y
    cr.save()
    rounded_rect(cr, x, y, w, h, 8.0)
    cr.set_source_rgba(0.06, 0.07, 0.09, 0.88)
    cr.fill_preserve()
    cr.set_source_rgba(color[0], color[1], color[2], 0.9)
    cr.set_line_width(1.5)
    cr.stroke()
    show_text(cr, text, x + pad_x, y + pad_y, size, (1, 1, 1, 1), max_width, bold)
    cr.restore()
    return w, h


class Overlay(Gtk.ApplicationWindow):
    def __init__(self, app, path):
        super().__init__(application=app)
        self.path = path
        self.items = []
        self.screen = {"x": 0.0, "y": 0.0, "w": 0.0, "h": 0.0}
        self.seq = None
        self.mtime = None
        self.empty_since = time.monotonic()
        self.set_title("OpenSkydive Draw Overlay")
        self.add_css_class("draw-overlay")
        self.set_decorated(False)
        self.set_can_target(False)
        self.set_default_size(1280, 800)
        self.area = Gtk.DrawingArea()
        self.area.set_can_target(False)
        self.area.set_draw_func(self.on_draw)
        self.set_child(self.area)
        self.connect("realize", self.make_click_through)
        self.connect("map", self.make_click_through)
        self.load(force=True)
        GLib.timeout_add(80, self.tick)

    def make_click_through(self, *_args):
        surface = self.get_surface()
        if surface is None:
            return
        try:
            surface.set_input_region(cairo.Region())
        except Exception:
            pass
        try:
            surface.set_opaque_region(cairo.Region())
        except Exception:
            pass

    def load(self, force=False):
        try:
            st = os.stat(self.path)
            key = (st.st_mtime_ns, st.st_size, st.st_ino)
        except OSError:
            return False
        if not force and key == self.mtime:
            return False
        try:
            with open(self.path, "r", encoding="utf-8") as f:
                doc = json.load(f)
        except Exception:
            return False
        if not isinstance(doc, dict):
            return False
        self.mtime = key
        self.seq = doc.get("seq")
        if isinstance(doc.get("screen"), dict):
            self.screen = doc["screen"]
        items = doc.get("items")
        self.items = items if isinstance(items, list) else []
        return True

    @staticmethod
    def _expired(it, now_ms):
        exp = it.get("expires_ms")
        return exp is not None and now_ms >= float(exp)

    @staticmethod
    def _opacity(it, now_ms):
        exp = it.get("expires_ms")
        if exp is None:
            return 1.0
        fade = float(it.get("fade_ms") or 800.0)
        if fade <= 0:
            return 1.0 if now_ms < float(exp) else 0.0
        return max(0.0, min(1.0, (float(exp) - now_ms) / fade))

    def tick(self):
        now_ms = time.time() * 1000.0
        self.load()
        live = [it for it in self.items if isinstance(it, dict) and not self._expired(it, now_ms)]
        visible = bool(live)
        if visible:
            self.empty_since = None
            if not self.get_visible():
                self.set_visible(True)
                self.fullscreen()
                self.present()
                self.make_click_through()
        else:
            if self.empty_since is None:
                self.empty_since = time.monotonic()
            if self.get_visible():
                self.set_visible(False)
        if visible or self.area.get_visible():
            self.area.queue_draw()
        # Idle out after 3 minutes with nothing to show; the client respawns us.
        if self.empty_since is not None and time.monotonic() - self.empty_since > 180:
            app = self.get_application()
            if app is not None:
                app.quit()
            return False
        return True

    def on_draw(self, _area, cr, width, height):
        now_ms = time.time() * 1000.0
        scr = self.screen or {}
        sx0 = float(scr.get("x", 0.0) or 0.0)
        sy0 = float(scr.get("y", 0.0) or 0.0)
        sw = float(scr.get("w", 0.0) or 0.0)
        sh = float(scr.get("h", 0.0) or 0.0)
        kx = width / sw if sw > 0 else 1.0
        ky = height / sh if sh > 0 else 1.0

        def pt(x, y):
            return (float(x) - sx0) * kx, (float(y) - sy0) * ky

        def rect(r):
            if not isinstance(r, (list, tuple)) or len(r) != 4:
                return (0.0, 0.0, 0.0, 0.0)
            x, y = pt(r[0], r[1])
            return x, y, float(r[2]) * kx, float(r[3]) * ky

        # Clear to transparent (not black) so the desktop shows through.
        cr.save()
        cr.set_operator(cairo.OPERATOR_SOURCE)
        cr.set_source_rgba(0, 0, 0, 0)
        cr.paint()
        cr.restore()
        cr.set_line_join(cairo.LINE_JOIN_ROUND)
        cr.set_line_cap(cairo.LINE_CAP_ROUND)

        for it in self.items:
            if not isinstance(it, dict) or self._expired(it, now_ms):
                continue
            op = self._opacity(it, now_ms)
            if op <= 0:
                continue
            cr.save()
            try:
                self.draw_item(cr, it, op, pt, rect, kx, ky, width, height)
            except Exception:
                pass
            cr.restore()

    def draw_item(self, cr, it, op, pt, rect, kx, ky, width, height):
        shape = it.get("shape", "")
        color = parse_color(it.get("color"))
        r, g, b, a = color
        alpha = a * op
        line_width = float(it.get("width") or 3.5)
        x, y, w, h = rect(it.get("rect") or [0, 0, 0, 0])
        anchor = it.get("anchor") or [0, 0]
        ax, ay = pt(anchor[0], anchor[1])
        pts = [pt(p[0], p[1]) for p in (it.get("points") or []) if isinstance(p, (list, tuple)) and len(p) >= 2]
        text = it.get("text") or ""
        cx, cy = x + w / 2.0, y + h / 2.0

        def label_near(px, py):
            if not text:
                return
            tw, th = text_size(cr, text, 14)
            lx = max(8.0, min(width - tw - 18.0, px - tw / 2.0 - 9.0))
            ly = max(8.0, min(height - th - 10.0, py))
            fill_pill(cr, text, lx, ly, 14, (r, g, b, alpha))

        if shape in ("box", "highlight"):
            if shape == "highlight":
                cr.save()
                rounded_rect(cr, x, y, w, h, 8.0)
                cr.set_source_rgba(r, g, b, 0.22 * op)
                cr.fill_preserve()
                cr.set_source_rgba(r, g, b, alpha)
                cr.set_line_width(line_width)
                cr.stroke()
                cr.restore()
            else:
                cr.save()
                rounded_rect(cr, x, y, w, h, 6.0)
                cr.set_source_rgba(0, 0, 0, 0.45 * op)
                cr.set_line_width(line_width + 3.0)
                cr.stroke()
                rounded_rect(cr, x, y, w, h, 6.0)
                cr.set_source_rgba(r, g, b, alpha)
                cr.set_line_width(line_width)
                cr.stroke()
                cr.restore()
            label_near(cx, ay + 4.0)

        elif shape in ("circle", "ellipse"):
            cr.save()
            cr.save()
            cr.translate(cx, cy)
            cr.scale(max(w / 2.0, 0.1), max(h / 2.0, 0.1))
            cr.arc(0, 0, 1.0, 0, 6.28318530718)
            cr.restore()
            cr.set_source_rgba(0, 0, 0, 0.45 * op)
            cr.set_line_width(line_width + 3.0)
            cr.stroke_preserve()
            cr.set_source_rgba(r, g, b, alpha)
            cr.set_line_width(line_width)
            cr.stroke()
            cr.restore()
            label_near(cx, ay + 4.0)

        elif shape in ("line", "arrow"):
            if len(pts) >= 2:
                import math

                p0, p1 = pts[0], pts[-1]
                dx, dy = p1[0] - p0[0], p1[1] - p0[1]
                d = math.hypot(dx, dy)
                ctrl = None
                if shape == "arrow" and not it.get("straight") and d > 1.0:
                    nx, ny = -dy / d, dx / d
                    if ny > 0 or (ny == 0 and nx > 0):
                        nx, ny = -nx, -ny
                    bend = min(d * 0.2, 80.0)
                    ctrl = ((p0[0] + p1[0]) / 2.0 + nx * bend, (p0[1] + p1[1]) / 2.0 + ny * bend)
                cr.save()
                cr.new_path()
                cr.move_to(*p0)
                if ctrl:
                    cr.curve_to(ctrl[0], ctrl[1], ctrl[0], ctrl[1], p1[0], p1[1])
                else:
                    cr.line_to(*p1)
                cr.set_source_rgba(0, 0, 0, 0.4 * op)
                cr.set_line_width(line_width + 3.0)
                cr.stroke_preserve()
                cr.set_source_rgba(r, g, b, alpha)
                cr.set_line_width(line_width)
                cr.stroke()
                if shape == "arrow":
                    fx, fy = ctrl if ctrl else p0
                    ang = math.atan2(p1[1] - fy, p1[0] - fx)
                    size = 14.0 + line_width
                    spread = math.pi / 7.0
                    for sgn in (-1.0, 1.0):
                        cr.move_to(*p1)
                        cr.line_to(
                            p1[0] - math.cos(ang + sgn * spread) * size,
                            p1[1] - math.sin(ang + sgn * spread) * size,
                        )
                    cr.set_source_rgba(r, g, b, alpha)
                    cr.set_line_width(line_width)
                    cr.stroke()
                cr.restore()
            label_near(ax, ay + 6.0)

        elif shape in ("stroke", "pen", "marker"):
            if len(pts) >= 2:
                cr.save()
                cr.new_path()
                cr.move_to(*pts[0])
                for p in pts[1:]:
                    cr.line_to(*p)
                if shape == "marker":
                    cr.set_source_rgba(r, g, b, 0.35 * op)
                    cr.set_line_width(max(14.0, line_width * 3.0))
                else:
                    cr.set_source_rgba(r, g, b, alpha)
                    cr.set_line_width(line_width if shape == "pen" else max(line_width, 2.5))
                cr.stroke()
                cr.restore()

        elif shape == "step":
            number = it.get("step")
            cr.save()
            cr.arc(ax, ay, 14.0, 0, 6.28318530718)
            cr.set_source_rgba(0.06, 0.07, 0.09, 0.9 * op)
            cr.fill_preserve()
            cr.set_source_rgba(r, g, b, alpha)
            cr.set_line_width(2.0)
            cr.stroke()
            cr.restore()
            if number is not None:
                t = str(number)
                tw, th = text_size(cr, t, 15, bold=True)
                show_text(cr, t, ax - tw / 2.0, ay - th / 2.0 - 1.0, 15, (1, 1, 1, op), bold=True)
            if text:
                lx = ax + 20.0
                ly = ay - 15.0
                if lx + 120 > width:
                    lx = max(8.0, ax - 140.0)
                fill_pill(cr, text, lx, ly, 14, (r, g, b, alpha))

        elif shape == "label":
            if text:
                tx = max(8.0, min(width - 60.0, ax))
                ty = max(8.0, min(height - 32.0, ay + 6.0))
                fill_pill(cr, text, tx, ty, 14, (r, g, b, alpha))

        elif shape in ("card", "answer"):
            cw = max(w, 300.0 if shape == "card" else 380.0)
            ch = max(h, 120.0 if shape == "card" else 200.0)
            px = x
            py = y
            if px + cw > width - 8.0:
                px = max(8.0, width - cw - 8.0)
            if py + ch > height - 8.0:
                py = max(8.0, height - ch - 8.0)
            cr.save()
            rounded_rect(cr, px, py, cw, ch, 14.0)
            cr.set_source_rgba(0.08, 0.09, 0.12, 0.88 * op)
            cr.fill_preserve()
            cr.set_source_rgba(r, g, b, 0.75 * alpha)
            cr.set_line_width(1.5)
            cr.stroke()
            cr.restore()
            font = 14 if shape == "card" else 15
            show_text(cr, text, px + 16.0, py + 14.0, font, (1, 1, 1, op), max_width=cw - 32.0)

        elif shape == "text":
            if text:
                show_text(cr, text, ax, ay, 16, (1, 1, 1, op))


def main():
    path = sys.argv[1] if len(sys.argv) > 1 else os.path.expanduser("~/.openskydive/draw.json")
    app = Gtk.Application(application_id="ai.openskydive.DrawOverlay")
    app.set_flags(Gio.ApplicationFlags.NON_UNIQUE)

    def activate(a):
        provider = Gtk.CssProvider()
        try:
            provider.load_from_data(b"window.draw-overlay { background-color: transparent; background-image: none; }")
        except Exception:
            try:
                provider.load_from_data("window.draw-overlay { background-color: transparent; }", -1)
            except Exception:
                pass
        display = Gdk.Display.get_default()
        if display is not None:
            Gtk.StyleContext.add_provider_for_display(display, provider, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION)
        win = Overlay(a, path)
        a.hold()
        if win.items:
            win.set_visible(True)
            win.fullscreen()
            win.present()

    app.connect("activate", activate)
    return app.run([])


if __name__ == "__main__":
    sys.exit(main())
