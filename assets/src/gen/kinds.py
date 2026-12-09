# Writes assets/src/kind-loop.html, kind-process.html and kind-graph.html (a workflow in Rust; a loop and a process in YAML); render with scripts/render_assets.sh.
import os

FONT = "-apple-system,Helvetica Neue,Arial,sans-serif"
OUT = os.path.join(os.path.dirname(__file__), "..")
CSS = """
:root{--agent:#2a9d8f;--verifier:#d63a46;--human:#f28c45;--engine:#264653;--ink:#1d2b33;--mute:#5b6b73}
*{box-sizing:border-box}
html,body{margin:0;background:#fff}
body{position:relative;font-family:%s;color:var(--ink)}
.b{position:absolute;border-radius:18px;display:flex;flex-direction:column;justify-content:center;align-items:center;text-align:center;padding:8px 14px;color:#fff}
.b h4{margin:0;font-size:26px;letter-spacing:.06em;font-weight:800}
.b p{margin:5px 0 0;font-size:18px;line-height:1.28;font-weight:600}
.b small{display:block;margin-top:5px;font-size:15px;opacity:.92;line-height:1.3}
.lane{display:inline-block;min-width:58px;height:32px;line-height:30px;border-radius:8px;background:rgba(255,255,255,.22);border:1.5px solid rgba(255,255,255,.75);font-size:15px;font-weight:700;margin:0 3px;padding:0 8px}
.lbl{position:absolute;font-size:15px;font-weight:800;letter-spacing:.12em;color:var(--mute);text-transform:uppercase}
.chip{position:absolute;height:50px;border-radius:12px;background:#fff;border:2px solid #d5e0e4;border-left-width:9px;display:flex;align-items:center;padding:0 16px;font-size:17px;font-weight:600;line-height:1.2}
.code{position:absolute;height:44px;border-radius:10px;background:#f1f5f7;border:1.5px solid #cdd9de;display:flex;align-items:center;padding:0 14px;font-family:ui-monospace,Menlo,monospace;font-size:16px;font-weight:600;color:#264653}
.cap{position:absolute;text-align:center;font-weight:800}
.phase{position:absolute;border:2.5px dashed #9fb3bb;border-radius:22px;background:#f6f9fa}
""" % FONT
DEFS = """<defs>
<marker id="a" viewBox="0 0 10 10" refX="7" refY="5" markerWidth="6.5" markerHeight="6.5" orient="auto"><path d="M0,0 L10,5 L0,10 z" fill="#264653"/></marker>
<marker id="r" viewBox="0 0 10 10" refX="7" refY="5" markerWidth="6.5" markerHeight="6.5" orient="auto"><path d="M0,0 L10,5 L0,10 z" fill="#d63a46"/></marker>
<marker id="o" viewBox="0 0 10 10" refX="7" refY="5" markerWidth="6.5" markerHeight="6.5" orient="auto"><path d="M0,0 L10,5 L0,10 z" fill="#f28c45"/></marker>
<marker id="g" viewBox="0 0 10 10" refX="7" refY="5" markerWidth="6.5" markerHeight="6.5" orient="auto"><path d="M0,0 L10,5 L0,10 z" fill="#7d8c93"/></marker>
</defs>"""

def box(x, y, w, h, style, title="", p="", small=""):
    inner = (f"<h4>{title}</h4>" if title else "") + (f"<p>{p}</p>" if p else "") + (f"<small>{small}</small>" if small else "")
    return f'<div class="b" style="left:{x}px;top:{y}px;width:{w}px;height:{h}px;{style}">{inner}</div>\n'

def arrow(d, kind="a", dash=False, w=3.5):
    colors = {"a": "#264653", "r": "#d63a46", "o": "#f28c45", "g": "#7d8c93"}
    da = ' stroke-dasharray="9 7"' if dash else ""
    return f'<path d="{d}" stroke="{colors[kind]}" stroke-width="{w}" fill="none"{da} marker-end="url(#{kind})"/>\n'

def text(x, y, s, color="#264653", size=18, anchor="middle", weight=800):
    return f'<text x="{x}" y="{y}" text-anchor="{anchor}" font-family="{FONT}" font-size="{size}" font-weight="{weight}" fill="{color}">{s}</text>\n'

def diamond(cx, cy, hw, hh, l1, l2=""):
    pts = f"{cx},{cy-hh} {cx+hw},{cy} {cx},{cy+hh} {cx-hw},{cy}"
    s = f'<polygon points="{pts}" fill="#fff" stroke="#264653" stroke-width="3.5"/>\n'
    if l2:
        return s + text(cx, cy - 3, l1, "#1d2b33", 20) + text(cx, cy + 21, l2, "#1d2b33", 20)
    return s + text(cx, cy + 7, l1, "#1d2b33", 20)

def page(w, h, svg, html, back=""):
    return (f'<!doctype html><meta charset="utf-8"><style>{CSS}body{{width:{w}px;height:{h}px}}</style>\n'
            f'{back}<svg width="{w}" height="{h}" style="position:absolute;left:0;top:0" xmlns="http://www.w3.org/2000/svg">{DEFS}\n{svg}</svg>\n{html}')

def mascot(x, y, size, caption=False):
    s = f'<img src="mark.png" style="position:absolute;left:{x}px;top:{y}px;width:{size}px;height:{size}px">\n'
    if caption:
        s += f'<div class="cap" style="left:{x-20}px;top:{y+size+4}px;width:{size+40}px;font-size:26px;letter-spacing:.04em;color:#264653">Relentless</div>\n'
    return s

def chip(x, y, w, s, color="#2a9d8f"):
    return f'<div class="chip" style="left:{x}px;top:{y}px;width:{w}px;border-left-color:{color}">{s}</div>\n'

def code(x, y, s):
    return f'<div class="code" style="left:{x}px;top:{y}px">{s}</div>\n'

# ---- the loop workflow ----------------------------------------------------------------------------------------------
svg = html = ""
html += mascot(30, 55, 190, True)
html += '<div class="lbl" style="left:290px;top:28px">Loop workflow: one job, repeated until it is verified</div>\n'
html += box(290, 80, 190, 140, "background:#fff;color:#1d2b33;border:2.5px solid #b9c8ce", "TASK", "what to do, and what failed before")
html += box(540, 80, 290, 140, "background:var(--agent)", "AGENT", "a fresh session every lap", "Claude Code · Codex · Copilot · …")
html += box(890, 80, 290, 140, "background:var(--verifier)", "VERIFIERS", "the step's contract", "all of them must be met")
html += box(1430, 95, 230, 110, "background:var(--engine)", "✔ DONE", "done_if is met")
html += box(1430, 292, 230, 90, "background:#eef2f4;color:#3d4d55;border:2.5px solid #b9c8ce", "GIVE UP", "abort_if: budget, time")
svg += arrow("M480,150 H536") + arrow("M830,150 H886") + arrow("M1180,150 H1212") + arrow("M1365,150 H1426")
svg += diamond(1290, 150, 75, 75, "gate:", "met?")
svg += text(1397, 138, "yes")
svg += arrow("M1290,225 V340 H685 V224", "r", True)
svg += text(985, 328, "no: again, with the reason, in a fresh session", "#d63a46", 19, weight=700)
svg += arrow("M1290,337 H1426", "g", True, 3) + text(1360, 324, "or give up", "#5b6b73", 16, weight=700)
html += chip(290, 410, 440, "YAML: <b>&nbsp;loop.yaml</b>&nbsp;and <b>&nbsp;rlt run</b>")
html += chip(760, 410, 440, "Rust: a <b>&nbsp;for</b>&nbsp;loop over step, verifier, gate", "#264653")
html += chip(1230, 410, 430, "a fresh session per lap · no context rot", "#f28c45")
open(os.path.join(OUT, "kind-loop.html"), "w").write(page(1700, 480, svg, html))

# ---- the process workflow -------------------------------------------------------------------------------------------
svg = html = ""
html += mascot(30, 14, 104)
html += '<div class="lbl" style="left:160px;top:34px">Process workflow: phases of steps, each held to its contract</div>\n'
back = '<div class="phase" style="left:50px;top:130px;width:800px;height:300px"></div><div class="phase" style="left:890px;top:130px;width:760px;height:300px"></div>\n'
html += '<div class="lbl" style="left:72px;top:148px">Phase 1 · Build</div><div class="lbl" style="left:912px;top:148px">Phase 2 · Ship</div>\n'
html += box(75, 205, 150, 110, "background:#fff;color:#1d2b33;border:2.5px solid #b9c8ce", "SCRIPT", "fetch")
html += box(265, 205, 170, 110, "background:var(--agent)", "AGENT", "design", "↻ verifiers + critic")
html += box(475, 205, 170, 110, "background:var(--agent)", "AGENT", "implement", "↻ verifiers + critic")
html += box(685, 205, 140, 110, "background:#fdf1e8;color:#a8561a;border:3px solid var(--human)", "HUMAN", "approves")
html += box(915, 205, 290, 110, "background:var(--agent)", "EACH ITEM", '<span class="lane">a</span><span class="lane">b</span><span class="lane">c</span>', "in parallel lanes: local, ssh, container")
html += box(1235, 205, 170, 110, "background:#fff;color:#1d2b33;border:2.5px solid #b9c8ce", "SCRIPT", "package")
html += box(1435, 205, 190, 110, "background:var(--engine)", "✔ DONE")
svg += arrow("M225,260 H261") + arrow("M435,260 H471") + arrow("M645,260 H681") + arrow("M825,260 H911") + arrow("M1205,260 H1231") + arrow("M1405,260 H1431")
svg += arrow("M755,315 V392 H350 V319", "o", True)
svg += text(552, 416, "a human's “no, change X” re-enters the step that wrote it", "#a8561a", 17, weight=700)
html += '<div class="chip" style="left:50px;top:452px;width:1600px;border-left-color:#d63a46">A failed step goes to the <b>&nbsp;task force</b>: it repairs the cause in place, re-enters an earlier step, or asks a human</div>\n'
html += chip(50, 524, 380, "YAML: <b>&nbsp;process.yaml</b>&nbsp;and <b>&nbsp;rlt run</b>", "#2a9d8f")
html += chip(450, 524, 380, "Rust: the <b>&nbsp;Flow</b>&nbsp;building blocks", "#264653")
html += chip(850, 524, 380, "verifiers, critic and ladders per step", "#d63a46")
html += chip(1250, 524, 400, "each · parallel · checkpoints · exam", "#f28c45")
open(os.path.join(OUT, "kind-process.html"), "w").write(page(1700, 600, svg, html, back))

# ---- the graph workflow ---------------------------------------------------------------------------------------------
svg = html = ""
html += mascot(30, 14, 104)
html += '<div class="lbl" style="left:160px;top:34px">Graph workflow: any control flow, written in Rust</div>\n'
html += box(60, 290, 190, 110, "background:var(--agent)", "AGENT", "analyze the change")
svg += diamond(400, 345, 78, 78, "big", "change?")
for i, y in enumerate((120, 214, 308)):
    html += box(560, y, 200, 76, "background:var(--agent)", "TRY", f"fork {i + 1}")
html += box(560, 470, 200, 76, "background:var(--agent)", "QUICK FIX", "one agent")
svg += arrow("M250,345 H318")
svg += '<path d="M478,345 H525" stroke="#264653" stroke-width="3.5" fill="none"/>\n' + text(502, 330, "yes")
svg += "<path d=\"M525,345 V158\" stroke=\"#264653\" stroke-width=\"3.5\" fill=\"none\"/>\n" + arrow("M525,158 H556") + arrow("M525,252 H556") + arrow("M525,346 H556")
svg += arrow("M400,423 V508 H556") + text(418, 466, "no", anchor="start")
svg += diamond(950, 345, 88, 88, "quick && slow", "verified?")
svg += "<path d=\"M760,158 H800 V345\" stroke=\"#264653\" stroke-width=\"3.5\" fill=\"none\"/><path d=\"M760,252 H800 V345\" stroke=\"#264653\" stroke-width=\"3.5\" fill=\"none\"/><path d=\"M760,346 H800 V345\" stroke=\"#264653\" stroke-width=\"3.5\" fill=\"none\"/>\n" + arrow("M800,345 H858")
svg += arrow("M760,508 H950 V436")
html += box(1130, 290, 190, 110, "background:var(--engine)", "MERGE", "keep the winner")
html += box(1400, 290, 190, 110, "background:var(--engine)", "✔ DONE")
svg += arrow("M1038,345 H1126") + text(1082, 333, "yes") + arrow("M1320,345 H1396")
html += box(1130, 130, 190, 110, "background:#fdf1e8;color:#a8561a;border:3px solid var(--human)", "HUMAN", "decides")
svg += arrow("M950,257 V185 H1126") + text(968, 222, "no", anchor="start")
svg += arrow("M1225,130 V80 H155 V286", "o", True)
svg += text(1000, 72, "the decision goes back: analyze again, with a note", "#a8561a", 17, weight=700)
html += '<div class="lbl" style="left:560px;top:92px">fan out: tries at once</div>\n'
html += '<div style="position:absolute;left:60px;top:600px;display:flex;gap:16px">' + "".join(f'<div class="code" style="position:static">{c}</div>' for c in ("if big_change { … }", "tries.par_iter()", "quick &amp;&amp; slow", "match … { None =&gt; rlt.block() }", "rlt.fork() · rlt.merge()")) + '</div>\n'
html += '<div class="chip" style="left:60px;top:660px;width:1530px;border-left-color:#264653">Rust only: any <b>&nbsp;if</b>, <b>&nbsp;for</b>, <b>&nbsp;match</b>, rayon, tokio or library. The engine gives it fresh sessions, verifiers, resume and human checkpoints</div>\n'
open(os.path.join(OUT, "kind-graph.html"), "w").write(page(1700, 740, svg, html))
