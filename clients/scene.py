"""Preview NEXT exploration and its visual events over the JSON Lines protocol."""

import argparse
from functools import lru_cache
import io
import json
import math
import os
from pathlib import Path
import subprocess
from time import monotonic
import tkinter as tk
from tkinter import ttk


WIDTH, HEIGHT = 632, 420
DESK, STAGE, INK, CARD, EDGE = "#e2eaf0", "#162936", "#1d3442", "#f4f9fb", "#567d91"


def interpolate(start, end, fraction):
    return {key: round(value + (end[key] - value) * fraction) for key, value in start.items()}


def movement_frame(event, fraction):
    """Return the placements for one visual frame without changing the scene."""
    if event["kind"] == "background":
        layers = {layer["index"]: interpolate(layer["from"], layer["to"], fraction)
                  for layer in event["layers"]}
        return layers, {}
    cards = {}
    for card in event["cards"]:
        if event["animation"] == "flip":
            position = card["from"] if fraction < 0.5 else card["to"]
            cards[card["id"]] = [(position, abs(math.cos(math.pi * fraction)), False)]
        else:
            # Offset echoes stay behind the moving card and disappear at rest.
            echoes = []
            if 0 < fraction < 1:
                for lag in (0.24, 0.12):
                    if fraction > lag:
                        echoes.append((interpolate(card["from"], card["to"], fraction - lag), 1, True))
            cards[card["id"]] = echoes + [(interpolate(card["from"], card["to"], fraction), 1, False)]
    return {}, cards


class Preview:
    def __init__(self, root, process, directory, image, photo_image, animate):
        self.root = root
        self.process = process
        self.directory = directory
        self.image = image
        self.photo_image = photo_image
        self.animate = animate
        self.busy = False
        self.previous = None
        self.photos = []
        self.root.title("令和版CardWirth 画面プレビュー")
        self.root.configure(background=DESK)
        self.canvas = tk.Canvas(root, width=WIDTH, height=HEIGHT, background=STAGE, highlightthickness=0)
        self.canvas.pack(padx=18, pady=(18, 10))
        self.message = tk.Label(root, background=DESK, foreground=INK, anchor="w", justify="left",
                                wraplength=WIDTH, font=("Yu Gothic UI", 11))
        self.message.pack(fill="x", padx=18)
        self.actions = ttk.Frame(root, padding=(18, 8, 18, 14))
        self.actions.pack(fill="x")

    @lru_cache(maxsize=24)
    def load_image(self, path, data, mask):
        try:
            if data:
                source = io.BytesIO(data)
            else:
                asset = (self.directory / path.replace("\\", "/")).resolve()
                if not asset.is_relative_to(self.directory):
                    return None
                source = asset
            with self.image.open(source) as original:
                if max(original.size) > 4096:
                    return None
                bitmap = original.convert("RGBA")
            if mask and bitmap.width and bitmap.height:
                key = bitmap.getpixel((0, 0))[:3]
                bitmap.putdata([(*pixel[:3], 0) if pixel[:3] == key else pixel
                                for pixel in bitmap.getdata()])
            return bitmap
        except (OSError, ValueError, self.image.DecompressionBombError):
            return None

    def draw_layer(self, layer):
        x, y, width, height = (layer[key] for key in ("x", "y", "width", "height"))
        if not (0 < width <= 4096 and 0 < height <= 4096):
            return
        if x >= WIDTH or y >= HEIGHT or x + width <= 0 or y + height <= 0:
            return
        kind = layer.get("kind")
        if kind == "text":
            rgb = "#%02x%02x%02x" % tuple(layer["rgba"][:3])
            self.canvas.create_text(x, y, anchor="nw", width=width, fill=rgb, text=layer["text"],
                                    font=("Yu Gothic UI", min(96, max(1, layer["font_size"]))))
        elif kind == "party_portrait":
            if layer["member_slot"] is not None:
                self.canvas.create_rectangle(x, y, x + width, y + height, outline=EDGE, dash=(3, 3))
                self.canvas.create_text(x + width / 2, y + height / 2, fill=CARD,
                                        text=f"冒険者 {layer['member_slot'] + 1}")
        else:
            if kind == "color":
                bitmap = self.image.new("RGBA", (1, 1), tuple(layer["rgba"]))
            else:
                bitmap = self.load_image(layer.get("image_path", ""), bytes(layer.get("image_bytes", ())),
                                         layer["mask"])
            if bitmap is not None:
                photo = self.photo_image(bitmap.resize((width, height)))
                self.photos.append(photo)
                self.canvas.create_image(x, y, anchor="nw", image=photo)

    def draw_card(self, card, position, width_factor, echo, clickable):
        x, y = position["x"], position["y"]
        width, height = 80 * card["scale"] / 100, 110 * card["scale"] / 100
        inset = width * (1 - width_factor) / 2
        tag = f"card-{card['id']}"
        self.canvas.create_rectangle(x + inset, y, x + width - inset, y + height,
                                     fill=EDGE if echo else CARD, outline=EDGE, width=2, tags=tag)
        if width_factor > 0.5 and not echo:
            self.canvas.create_text(x + width / 2, y + height / 2, width=max(1, width - 10),
                                    text=card["label"], fill=INK, justify="center",
                                    font=("Yu Mincho", 10, "bold"), tags=tag)
        if clickable:
            self.canvas.tag_bind(tag, "<Button-1>", lambda _: self.request("click", card["id"]))

    def draw(self, scene, frame=None, clickable=False):
        self.canvas.delete("all")
        self.photos.clear()
        layers, positions = frame if frame else ({}, {})
        backgrounds = [layer | layers.get(index, {})
                       for index, layer in enumerate(scene.get("background_layers", ()))]
        for layer in backgrounds:
            if not layer["foreground"]:
                self.draw_layer(layer)
        for card in scene.get("cards", ()):
            for position, width, echo in positions.get(card["id"], [(card, 1, False)]):
                self.draw_card(card, position, width, echo, clickable)
        for layer in backgrounds:
            if layer["foreground"]:
                self.draw_layer(layer)

    def request(self, command, card_id=None, **fields):
        if self.busy:
            return
        self.busy = True
        for child in self.actions.winfo_children():
            child.destroy()
        if card_id is not None:
            fields["id"] = card_id
        try:
            self.process.stdin.write(json.dumps(dict(version=1, command=command, **fields)) + "\n")
            self.process.stdin.flush()
            reply = json.loads(self.process.stdout.readline())
        except (OSError, ValueError) as error:
            self.show_error(f"エンジンの応答を読み取れませんでした。\n{error}")
            return
        if "error" in reply:
            self.show_error(reply["error"])
            return
        result = reply["result"]
        visual_events = result.pop("visual_events", ())
        events = iter(visual_events if self.animate else ())
        self.message.configure(text="")
        self.replay(events, result)

    def show_error(self, message):
        self.busy = False
        if self.previous is not None:
            self.show_result(self.previous)
        self.message.configure(text=message)

    def replay(self, events, result):
        event = next(events, None)
        if event is None:
            self.show_result(result)
            return
        if event["kind"] == "wait":
            self.draw(event["scene"])
            deadline = monotonic() + event["millis"] / 1000

            def wait():
                remaining = deadline - monotonic()
                if remaining > 0:
                    self.root.after(min(1000, math.ceil(remaining * 1000)), wait)
                else:
                    self.replay(events, result)

            self.root.after(0, wait)
            return
        started = monotonic()

        def tick():
            fraction = min(1, (monotonic() - started) / 0.32)
            self.draw(event["scene"], movement_frame(event, fraction))
            if fraction < 1:
                self.root.after(16, tick)
            else:
                self.replay(events, result)

        tick()

    def show_result(self, result):
        self.busy = False
        self.previous = result
        phase = result.get("phase")
        cards = result.get("cards", result.get("scene_cards", ()))
        self.draw(result | {"cards": cards}, clickable=phase == "area")
        message = "".join(span["text"] for span in result["spans"]) if "spans" in result else result.get("message", "")
        if phase == "battle":
            message = "戦闘を確認するにはテキストクライアントを使ってください。"
        elif result["finished"] and not message:
            message = "冒険が終了しました。"
        self.message.configure(text=message)
        if phase == "area":
            options = [("click", card["id"], card["label"]) for card in cards]
        else:
            options = [("choose", choice["id"], choice["label"]) for choice in result.get("choices", ())]
        for index, (command, card_id, label) in enumerate(options):
            button = ttk.Button(self.actions, text=label,
                                command=lambda c=command, i=card_id: self.request(c, i))
            button.grid(row=index // 3, column=index % 3, padx=(0, 6), pady=2, sticky="w")
            if index == 0:
                button.focus_set()


def main():
    parser = argparse.ArgumentParser(description="NEXTシナリオの画面・移動演出を確認します")
    parser.add_argument("summary", type=Path)
    parser.add_argument("--party-size", type=int, choices=range(1, 7), default=2)
    parser.add_argument("--engine", type=Path)
    parser.add_argument("--no-motion", action="store_true", help="移動演出と待機を省略する")
    args = parser.parse_args()
    try:
        from PIL import Image, ImageTk
    except ImportError:
        parser.exit(1, "画面プレビューには Pillow が必要です。\n")
    binary = "cardwirth-engine.exe" if os.name == "nt" else "cardwirth-engine"
    engine = args.engine or Path(__file__).resolve().parents[1] / "target" / "debug" / binary
    summary = args.summary.resolve()
    root = tk.Tk()
    with subprocess.Popen([engine], stdin=subprocess.PIPE, stdout=subprocess.PIPE, encoding="utf-8") as process:
        try:
            viewer = Preview(root, process, summary.parent, Image, ImageTk.PhotoImage, not args.no_motion)
            viewer.request("start", path=str(summary), party_size=args.party_size, visual_playback=True)
            root.mainloop()
        finally:
            process.stdin.close()


if __name__ == "__main__":
    main()
