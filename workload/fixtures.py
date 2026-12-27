"""Fixture inputs. The page server never reads the task manifest or its oracle."""

from html import escape

# Each record supplies a widget, a synthetic title and its actual source data.
PAGES = {
    "t01": ("draft", "Atlas notes", ""),
    "t02": ("route", "Ridge trail", "Summit"),
    "t03": ("journal", "Survey journal", "Granite"),
    "t04": ("filter", "Field equipment", "Map,Beacon,Compass,Lamp"),
    "t05": ("retry", "Shuttle board", "Gate 4"),
    "t06": ("timer", "Weather station", ""),
    "t07": ("media", "Silent soundtrack check", ""),
    "t08": ("transfer", "Tile transfer", ""),
    "t09": ("journal", "Glacier log", "Icefall"),
    "t10": ("quote", "Ferry fares", "7"),
    "t11": ("route", "Island guide", "Jetty"),
    "t12": ("fetch", "Summit weather", "Clear"),
    "t13": ("seats", "Train carriage", "C7"),
    "t14": ("details", "Station guide", "Platform 5"),
    "t15": ("filter", "Supply depot", "Rope,Gloves,Stove,Flask"),
    "t16": ("canvas", "Swatch book", "36,154,112"),
    "t17": ("map", "Harbour chart", "70"),
    "t18": ("sort", "Reading list", "Wind,Cloud,Fog,Rain"),
    "t19": ("journal", "Water survey", "Delta"),
    "t20": ("quote", "Museum tickets", "13"),
    "t21": ("details", "Library desk", "Shelf 8"),
    "t22": ("seats", "Observatory", "A4"),
    "t23": ("fetch", "Coral archive", "Lagoon"),
    "t24": ("map", "Park survey", "30"),
    "t25": ("route", "Creek trail", "Bridge"),
    "t26": ("canvas", "Sky palette", "24,80,190"),
    "t27": ("filter", "Tree index", "Pine,Cedar,Ash,Birch"),
    "t28": ("sort", "Supply list", "Tent,Flint,Mug,Cord"),
    "t29": ("journal", "Coast diary", "Reef"),
    "t30": ("quote", "Cable car", "19"),
    "t31": ("seats", "Theatre plan", "D6"),
    "t32": ("details", "History index", "Volume 3"),
    "t33": ("fetch", "Forest register", "Oak"),
    "t34": ("map", "River path", "45"),
    "t35": ("canvas", "Sunset palette", "222,105,35"),
    "t36": ("route", "Forest loop", "Lookout"),
    "t37": ("journal", "Summit notes", "Quartz"),
    "t38": ("sort", "Animal index", "Wolf,Elk,Fox,Bear"),
}


def button(key: str, label: str) -> str:
    return f'<button type="button" id="{key}">{escape(label)}</button>'


def widget(kind: str, data: str) -> str:
    if kind == "draft":
        return ('<label>Unsaved draft <textarea id="draft" rows="4"></textarea></label>'
                + button("review", "Review") + button("edit", "Edit")
                + '<pre id="preview"></pre>')
    if kind == "route":
        return (f'<a id="open" href="?view=map#stop">View {data}</a> '
                + button("back", "Back to index") + '<h2 id="stop">Index</h2>')
    if kind == "journal":
        sections = "".join(
            f"<section><h2>{data} / {i}</h2><p>Plot {i * 7} covers {i * 13} hectares. "
            f"Survey team {i % 4 + 1} marked {i * 2} observations along the trail. "
            f"Elevation at the last marker was {i * 23} metres.</p></section>"
            for i in range(1, 91)
        )
        return ('<div class="bar">' + button("mark", "Mark this position")
                + button("clear", "Remove mark") + '<output id="markY"></output></div>' + sections)
    if kind in ("filter", "sort"):
        items = "".join(f"<li>{name}</li>" for name in data.split(","))
        controls = ('<label>Find <input id="query" type="search"></label>'
                    if kind == "filter" else button("sort", "Sort by name"))
        return controls + button("reset", "Reset") + f"<ul>{items}</ul>"
    if kind == "retry":
        return button("load", "Check service") + button("retry", "Retry") + '<p id="result"></p>'
    if kind == "fetch":
        return button("load", "Look up record") + button("clear", "Clear") + '<p id="result"></p>'
    if kind in ("timer", "media", "transfer"):
        player = ('<audio id="player" controls preload="none" src="/silence.wav"></audio>'
                  if kind == "media" else "")
        return (player + button("start", "Start") + button("pause", "Pause")
                + '<output id="count">0</output>')
    if kind == "quote":
        return (f'<p>Unit price <span id="rate">{data}</span></p>'
                '<label>Quantity <input id="quantity" type="number" min="1" value="1"></label>'
                + button("reset", "Reset") + f'<output id="total">{data}</output>')
    if kind == "seats":
        return "".join(
            f'<label><input type="checkbox" id="seat{i}" value="{seat}">{seat}</label>'
            for i, seat in enumerate(["B3", data, "F1"])
        ) + '<output id="booking"></output>'
    if kind == "details":
        return f'<details id="panel"><summary id="toggle">Directions</summary><p>{data}</p></details>'
    if kind == "canvas":
        return ('<canvas id="sample" width="400" height="180">Colour swatch</canvas>'
                + button("paint", "Apply colour") + button("clear", "Clear"))
    if kind == "map":
        return ('<svg viewBox="0 0 100 80" width="240" aria-label="Trail" role="img">'
                '<polyline id="trail" points="5,40 95,40" fill="none" stroke="#17755c" '
                'stroke-width="4"></polyline></svg>'
                + button("detour", "Show detour") + button("reset", "Direct route"))
    raise ValueError(kind)


def page(key: str, document: int) -> bytes:
    kind, title, data = PAGES[key]
    source = data if kind in ("route", "map", "canvas") else ""
    return f"""<!doctype html>
<html lang="en" data-id="{key}" data-document="{document}" data-kind="{kind}"
      data-source="{escape(source, quote=True)}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>{title} | {key}</title>
<style>
body {{ margin: 0 auto; max-width: 46rem; padding: 2rem 1rem;
        font: 17px/1.5 system-ui, sans-serif; color: #193731; background: #f4f8f6; }}
main {{ background: white; padding: 1.2rem; border: 1px solid #d0ded9; border-radius: .6rem; }}
small, output {{ font-variant-numeric: tabular-nums; color: #21664e; }}
button, input, textarea, summary {{ font: inherit; padding: .45rem; }}
button {{ background: #195947; color: white; border: 0; border-radius: .3rem;
          margin: .35rem .5rem .35rem 0; cursor: pointer; }}
button:disabled {{ opacity: .55; }}
label, audio, canvas, svg, textarea {{ display: block; margin: 1rem 0; max-width: 100%; }}
textarea {{ width: 90%; }} pre {{ white-space: pre-wrap; }}
section {{ min-height: 10rem; border-top: 1px solid #dadede; }}
.bar {{ position: sticky; top: 0; background: white; }}
@media (max-width: 36rem) {{
  /* The numeric mark must not add a line and move the reading position. */
  .bar {{ display: grid; grid-template-columns: 1fr 1fr 5ch; align-items: center; gap: .35rem; }}
  .bar button {{ margin: .35rem 0; padding: .35rem; font-size: .875rem; }}
  .bar output {{ text-align: right; }}
  input {{ box-sizing: border-box; max-width: 100%; }}
}}
</style>
<link rel="icon" href="data:,">
</head>
<body>
<small>ODIN / {key} / {kind}</small>
<h1>{title}</h1>
<main>
<p>State <output id="status" aria-live="polite">Ready</output></p>
{widget(kind, data)}
</main>
<script src="/page.js"></script>
</body></html>""".encode("utf-8")
