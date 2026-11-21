# AtomaCode v1 UI design spec

- Status: **draft for owner review** (2026-11-09).
- **Superseded look (2026-11-14):** ADR 0015 replaces the "Mint Hairline" world of §1 and the values of §3 with the paper-and-ink redesign (Paper and Negative prints, bundled fonts, square corners). `theme.rs` and ADR 0015 own the colours and fonts until §3 is rewritten. Layout (§2), behaviour and the component structure below still hold.
- Inspiration: two reference videos supplied by the owner (Video A, a reel of animated dark UI components; Video B, a cinema seat-booking phone app).
- Method: three independent designs ("Cinematic calm", "Living components", "Workhorse"), each scored by three judges (fidelity to the references, daily usability, egui feasibility), then synthesized into this spec.
- Scope: the approved AtomaCode v1 plan (ADR 0005). Where this spec conflicted with that plan, the plan won. Those edits are marked **(plan)**.

Base design: "Workhorse: Mint Hairline" (highest total, 20.5). It adds the judges' must-keep items from "Cinematic Calm" and "Live Wire" and removes every must-drop item. Where judges disagreed, usability won first, then feasibility, then fidelity.

All contrast ratios below were computed from the hex values with the WCAG 2.x relative-luminance formula. They have not been measured on a running build.

---

## 1. Concept

AtomaCode is a flat, dense, near-black workbench. The code sits in the darkest layer and never moves. Panels sit flush against each other with 1px hairlines between them, so no space goes to gaps between cards.

The identity comes from the visual language of the two videos, not from their effects: pill shapes, chips, letter-spaced small-caps labels, one warm off-white primary button per surface, mint for "live / selected", and rose and wine for errors. One static arc of warm light marks the top edge of the code view, which plays the role of the "screen".

Motion is used only for real state changes. Every animation ends within 1.6 s, except the loading orb, which runs only while loading and stops after 8 s. An idle window requests zero repaints.

### Taken from Video B (seat booking)

- **Palette.** The panels use B's violet-black canvas `#0F0E11`. The segmented track is `#141316` and the raised ramp is `#16151A` / `#1B1A1F` / `#232227`. Other colours from B:
  - mint `#7EDCAA` is the only "live / selected" accent;
  - wine `#482A2D` marks error strokes;
  - warm off-white `#F3F1ED` is the only primary-button fill;
  - the disabled fill is `#1E1D22` and the handle is `#3C393D`.
- **The SCREEN arc.** A static 1px warm arc sits on the boundary between the tab strip and the code. A full arc with a light spill heads the empty-state hero.
- **The segmented time selector.** It becomes the Files | Instances switch.
- **The bottom sheet** (tag, title, subtitle, then an outlined pill beside a warm pill):
  - its layout becomes the changed-on-disk banner;
  - its motion (rise 16px and fade) becomes the unsaved-changes sheet;
  - its top-only corner radius becomes the Output panel's.
- **The seat legend** (category by shape and colour). It becomes the instance class glyphs and the legend row.
- **The "• View from B4" chip.** It becomes the rustudio link chip and the "new lines" chip.
- **The small-caps micro labels** ("SCREEN", "UP CLOSE"). They become section labels, banner tags and Output separator rows.

### Taken from Video A (component reel)

- **Sunken inner stage.** It becomes the code layer `#0C0B0E`, the darkest surface in the window.
- **Border Beam.** One 900 ms lap around the link chip when rustudio connects. It uses A's magenta, violet and cyan hues and ends in mint.
- **Thinking orb.** The dotted sphere appears in three places:
  - the Output "waiting" pill, where it turns once and then holds still;
  - the folder-loading row, where it turns only while loading, for at most 8 s;
  - a static dotted ring, used as the link chip's "waiting" glyph.
- **Liquid metal.** A metallic ring surrounds the empty-state "Open folder" pill. It turns 90° once per hover.
- **Gooey.** The segmented pill's leading edge stretches up to 6px while it slides.
- **Rim light.** A 1px 4% white line runs along the top edge of the banner card and the modal sheet.

### Review decisions applied

| Topic | Decision | Reason |
|---|---|---|
| Panel structure | Flush hairline panels. No floating cards on `#060606`. | Usability (code space) and feasibility outrank fidelity. |
| Selected segment | Muted `#232227`, not warm white | Usability: a permanent bright patch in the periphery. |
| Header marquee, stat tiles, Output drag handle, seat-grid empty state | Removed | Fidelity and usability must-drops. |
| Beam around Output while streaming, beam laps on save, halo per output batch, text shimmer, ribbed orb | Removed | Usability and feasibility must-drops (sustained repaints). |
| Jump to error | Instant scroll and a static band. No fade. | Usability must-drop (motion in the code area, contrast at the band peak). |
| Banner entry | Height appears at once; content fades in | Feasibility must-drop (animated height reflows the code). |
| Instance class glyphs | Shape plus colour plus legend row. No S/L/M letters. Since 2026-11-15 the shapes are pictograms (§3.7). | Shape meets the same colour-independence need. Letters at 9.5px render soft without hinting, and fidelity dropped them. The initials among the file icons are drawn as strokes, not set in a font, for that reason. |
| Keyboard routes (Ctrl+Shift+E/U, Esc, F8, Ctrl+B/J), Ln/Col | Kept | Usability must-keeps. They make approved surfaces reachable by keyboard and add no new data or panels. |
| Liquid-metal folder pill in the side panel | Removed | It repeats the status-bar folder chip, costs tree height, and its looping sweep was a feasibility must-drop. |

---

## 2. Layout

### Regions

Panels are added in this order: status bar, side panel, Output, central panel. Earlier panels take the outer space, so the status bar spans the full width, the side panel keeps its full height, and Output spans only the editor column.

| Region | Placement | Size | Contents |
|---|---|---|---|
| Native title bar | OS | about 23px maximised, about 31px windowed (Windows 10, 100% scaling, estimate) | Window title only |
| Status bar | Bottom panel, added 1st, full width | 24px fixed, 1px top hairline | Left: folder chip, link chip, message slot. Right: `Ln {l}, Col {c}` |
| Side panel | Left panel, added 2nd, full height above the status bar | 248px default including its 1px right hairline. Resizable 180–420px. Ctrl+B hides it. | Header 36px (segmented switch), label row 24px, tree (22px rows), legend row 24px (Instances tab only; wraps to 44px when narrow) |
| Output | Bottom panel, added 3rd, editor column only | 180px default. Resizable from 96px to 60% of the client height. Ctrl+J hides it. | Header 28px, rows 18px, "new lines" chip |
| Tab strip | Top of the central panel | 34px including a 1px bottom hairline | Tab pills 26px tall at y=4, 6px left inset, 2px gaps. The static arc sits on the bottom edge. |
| Banner slot | Under the tab strip | 0 or 40px (6px margin plus 34px card) | Changed / deleted / save-failed card for the active buffer only |
| Code view | Rest of the central panel | 1672 x 779px at a 1920x1017 client | Pinned gutter and code widget (ADR 0006), or the empty-state hero |
| Overlays | egui Modal and tooltips | Sheet 420px wide | Unsaved-changes sheet, tooltips |

**Window sizing.**
- Start at an inner size of 1440x900, with a minimum of 800x500.
- On the first frame, read `ctx.input(|i| i.viewport().monitor_size)`. If the monitor is smaller than 1480x980, send `ViewportCommand::Maximized(true)`. A 1366x768 screen therefore never gets a window larger than itself.

**Window title.** Set it with `ViewportCommand::Title`, and only when the string changes.
- No folder: `AtomaCode`
- Folder open: `{folder} — AtomaCode`
- File active: `{file} — {folder} — AtomaCode`
- Prefix `● ` while any buffer is dirty.

### Code capacity

These figures are estimates. They assume Consolas 14px with a 7.7px advance, 20px lines, and a gutter of 43px plus an 8px text margin.

| Client area | Code view | Full lines | Columns |
|---|---|---|---|
| 1920x1017 (1080p, maximised) | 1672x779 | 38 (36 with banner) | about 209 |
| 1366x705 (768p, maximised) | 1118x467 | 22 | about 137 |
| 1366x705, Output hidden (Ctrl+J) | 1118x647 | 31 | about 137 |
| 1366x705, both panels hidden | 1366x647 | 31 | about 169 |

### Wireframe: main window on a 1920x1080 display, maximised

The client area is 1920x1017 (estimate). The drawing is not to scale horizontally.

Legend: `*` dirty dot, `o` amber ring (disk change) or error glyph, `^` warning glyph, `|` jump marker in the gutter lane, `==` static jump band.

```
x=0                 x=248                                                                    x=1919
+---------------------------------------------------------------------------------------------------+
| native title bar: "* Main.server.luau - rbx-castle - AtomaCode"            _  []  X               |  OS, ~23px (estimate)
+--------------------+------------------------------------------------------------------------------+  y=0
|((Files) Instances )| (Main.server.luau *) (init.luau  Shared) (Util.luau o) (init.luau  Client)   |  tab strip 34
|                    |________________________________.--''''''''''--.______________________________|  static 1px warm arc
| RBX-CASTLE         | [CHANGED ON DISK  Util.luau changed on disk.        ( Keep mine ) (Reload)]  |  banner slot 40, only when needed
| > .vscode          |    1   local Players = game:GetService("Players")                            |  code view, bg #0C0B0E
| v src              |    2   local Util = require(game.ReplicatedStorage.Util)                     |  38 lines (36 with banner) x ~209 cols
|   v server         |    3                                                                         |
|     Main.server.l *|   ..                                                                         |
|   > shared         ||  12   local hp = character.Humanoid.Health ============= jump band          |  static, until next edit
| default.project.j  |   13   if hp <= 0 then                                                       |
| sourcemap.json     |   ..                                                                         |
|                    |                                                                              |
|                    |/----------------------------------------------------------------------------\|  y=813, Output 180 (16px top corners)
|                    |  OUTPUT  LIVE  rbx-castle                           1 warning  .  1 error    |  header 28
|                    |  12:04:31      Server started                                                |  rows 18
|                    |  12:04:33  ^   Infinite yield possible on ReplicatedStorage:WaitForChild     |  warn row, amber wash
|                    |  12:04:35  o   attempt to index nil   ServerScriptService.Main:12            |  error row, wine wash
|                    |                                                           ( 3 new lines v )  |
+--------------------+------------------------------------------------------------------------------+  y=993
| (rbx-castle)  (o rustudio . rbx-castle)  Saved Main.server.luau                  Ln 12, Col 5     |  status bar 24
+---------------------------------------------------------------------------------------------------+  y=1016
```

### Layout v2 (ADR 0008, accepted 2026-11-12; built in M2b)

**Regions.** Panels are added in this order: status bar, side panel, bottom panel, central panel.

**The right dock is gone (ADR 0022, 2026-11-15).** The agents have a window of their own, §4.35. The Agent panel row below, the wireframe's `AGENT` column and the capacity table show the layout as it was from M5 to M16; the editor now has that width too.

| Region | Placement | Size | Contents |
|---|---|---|---|
| Side panel | Left, full height above the status bar | As today: 248px, 180–420px, Ctrl+B | The label row with the view's micro label, then the view. Its icon switch is in the header band above it (§4.5, since 2026-11-14); until then the panel had a 36px header for it. |
| Agent panel (M5 to M16; replaced by the agent window, §4.35) | Right, full height above the status bar | 400px default, 320–720px, Ctrl+Alt+B. Hidden until M5. | §4.26 (M5). M2b reserves only the slot. |
| Bottom panel | Bottom, editor column only (between the docks) | As Output today: 180px, 96px to 60% of the client height. Ctrl+J. | Header 28px with tabs (§4.13), then the selected tab's body. |
| Central panel | The rest | — | Tab strip, banner slot, find bar, code view, as today |

**Side views**, in switch order. Each appears when its milestone ships:

| View | Glyph | Shortcut | Ships |
|---|---|---|---|
| Files | Folder outline (§4.3, 14px) | Ctrl+Shift+E | built |
| Instances | Three stacked class glyph squares | Ctrl+Shift+E pressed again (as today) | built |
| Search | A magnifier: a 1.5px ring of 9px plus a 4px handle | Ctrl+Shift+F | M2b |
| Source control | A branch: two 3px dots joined by a 1.5px curve | Ctrl+Shift+G | M9 |

**Bottom tabs**: Output (built), Problems (M6, Ctrl+Shift+M), Terminal (M8, Ctrl+`), Debug (M12, if built).

**Session.** The session (§4.22) adds the bottom tab and the width or height of each of the three panels.

**Wireframe: v2 with every dock open, 1920x1080 maximised.** Not to scale horizontally.

```
x=0                 x=248                                                  x=1520               x=1919
+--------------------+-------------------------------------------------------+---------------------+  y=0
|( [F] [I] (S) )     | (Main.server.luau *) (init.luau  Shared)              | AGENT  (M5)         |  side switch 36 / tab strip 34
| SEARCH             |___________________.--''''''--.________________________|                     |
| [ hp            ]  |    1   local Players = game:GetService("Players")     |  transcript         |
| [Aa][W][.*]   [>]  |    2   local Util = require(...)                      |                     |
| 3 results, 2 files |   ..                                                  |                     |
| v Main.server.luau 2|  12   local hp = character.Humanoid.Health           |                     |
|    12 local hp = ch |                                                       |                     |
|    13 if hp <= 0   |/-----------------------------------------------------\|                     |
| v Util.luau      1 |  OUTPUT  problems  terminal     LIVE rbx-castle  0 . 1 |                     |  bottom tabs 28
|    40 hp = math... |  12:04:35  o  attempt to index nil  ...Main:12        | [ composer        ] |
+--------------------+-------------------------------------------------------+---------------------+  y=993
| (rbx-castle)  (o rustudio . rbx-castle)                                          Ln 12, Col 5     |  status bar 24
+---------------------------------------------------------------------------------------------------+
```

**Capacity with the agent panel open** (estimates, same metrics as above):

| Client area | Code view width | Columns |
|---|---|---|
| 1920x1017, side + agent open | 1272px | about 158 |
| 1366x705, side + agent open | 718px | about 86 |
| 1366x705, agent open, side hidden | 966px | about 118 |

---

## 3. Design tokens

### 3.1 Colours

| Name | Hex | Use |
|---|---|---|
| bg.code | `#0C0B0E` | Code view, gutter, editor empty states. The darkest layer (Video A's sunken stage). Also the eframe clear colour. |
| bg.panel | `#0F0E11` | Side panel, tab strip, Output, status bar (Video B canvas) |
| bg.track | `#141316` | Segmented track (Video B time selector) |
| bg.surface | `#16151A` | Banner card, modal sheet, tooltip, waiting pill |
| bg.raised | `#1B1A1F` | Hover fill for rows, tabs and ghost/outlined buttons; waiting link chip; folder chip hover |
| bg.pill | `#232227` | Active tab, selected segment, tree cursor row, "new lines" chip |
| bg.pill.hover | `#2C2B2E` | Disc behind a hovered close ×, scrollbar handle (Video B available seat) |
| bg.disabled | `#1E1D22` | Disabled button fill (Video B disabled Continue) |
| code.current | `#1A191F` | Current-line band while the editor has focus |
| code.selection | `#213229` | Text selection |
| code.jump | `#2A1A1D` | Band on the jump-target line |
| line.hairline | `#232126` | Panel separators, tab strip bottom, track border, Output top edge, separator-row rules |
| line.strong | `#34323A` | Borders of pills, chips, cards and the modal |
| line.handle | `#3C393D` | Modal handle, scrollbar hover, splitter hover (Video B sheet handle) |
| text.primary | `#ECEAE6` | Titles, active labels, current line number |
| text.code | `#D7D4CF` | Code default, Output info lines, folder labels |
| text.secondary | `#A6A2AB` | File labels, inactive tabs, subtitles, status text |
| text.muted | `#8C8892` | Micro labels, timestamps, captions, legend, status messages |
| text.gutter | `#827E88` | Line numbers on bg.code only. Also chevrons and outline glyphs (non-text). |
| text.disabled | `#5C5962` | Disabled text; decorative "other file" glyph |
| mint | `#7EDCAA` | Caret, focus rings, LIVE tag, connected separator, live edge, connected chip border (35%), save check, last-jumped bar, beam head |
| mint.dot | `#8BD7B6` | Connected dot (Video B chip dot) |
| mint.wash | `#1C2620` | Connected chip fill |
| primary.fill | `#F3F1ED` | Primary pill (hover `#FFFFFF`, pressed `#DAD7D1`), arcs (Video B primary pill) |
| primary.text | `#141316` | Text on primary pills |
| warn | `#E9B864` | Warning text and glyph, disk-change ring and tag, mismatch dot and text, UNSAVED tag |
| warn.wash | `#2A2216` | Warning rows, mismatch chip fill |
| warn.line | `#5A4524` | Mismatch chip border |
| error | `#F0918A` | Error text and glyph, port-busy dot and text, jump line number and marker, danger button text |
| error.wash | `#241619` | Error rows, save-failed banner, port-busy chip fill |
| wine | `#482A2D` | Save-failed banner border, port-busy chip border (Video B recliner) |
| link | `#7FD3EA` | Location spans in Output; Script glyph |
| glyph.local | `#9CC2FF` | LocalScript glyph |
| glyph.module | `#C49BFF` | ModuleScript glyph, .luau/.lua file glyph |
| beam | `#7EDCAA` → `#5ED6E8` → `#8A6CFF` → `#E255C8` → alpha 0 | Connect lap only (Video A Border Beam hues, ending in mint) |
| metal | `#FFFFFF`, `#B9B6BE`, `#5A5760`, `#F3F1ED` | Ring on the hero "Open folder" pill only |
| backdrop | `#000000` at 55% | Modal backdrop (no blur) |
| shadow | `#000000` at 60% | Modal and tooltip shadow |
| rim | `#FFFFFF` at 4% | Top rim light on the banner card and the modal sheet |

### 3.2 Contrast: every text/background pair used

AA requires 4.5:1 for text.

| Text | Background | Ratio | Where |
|---|---|---|---|
| text.primary `#ECEAE6` | bg.panel `#0F0E11` | 16.02 | Active-file tree label, Output header, status primary |
| text.code `#D7D4CF` | bg.panel | 13.02 | Folder labels, Output info lines, instance container labels |
| text.secondary `#A6A2AB` | bg.panel | 7.68 | File labels, inactive tabs, status folder name, Ln/Col, Output subtitle, loading text |
| text.muted `#8C8892` | bg.panel | 5.55 | Micro labels, timestamps, legend, status messages, "No folder", inert instance labels |
| mint `#7EDCAA` | bg.panel | 11.64 | LIVE tag, connected separator row |
| warn `#E9B864` | bg.panel | 10.54 | Warning count |
| error `#F0918A` | bg.panel | 8.36 | Error count, port-busy subtitle, error status messages |
| link `#7FD3EA` | bg.panel | 11.37 | Location span on info rows |
| text.primary | live-edge spill (worst case `#161A1A`) | 14.60 | Output header over the mint spill |
| text.secondary | live-edge spill | 7.00 | Output subtitle over the spill |
| text.muted | live-edge spill | 5.06 | "OUTPUT" label over the spill |
| mint | live-edge spill | 10.62 | LIVE tag over the spill |
| warn | live-edge spill | 9.61 | Warning count over the spill |
| text.secondary | bg.track `#141316` | 7.38 | Unselected segment label |
| text.primary | bg.track | 15.41 | Hovered unselected segment label |
| text.primary | bg.pill `#232227` | 13.15 | Active tab, selected segment, "new lines" chip, tree cursor row |
| text.code | bg.pill | 10.69 | Folder label on the cursor row |
| text.secondary | bg.pill | 6.30 | File label on the cursor row |
| text.muted | bg.pill | 4.55 | Duplicate-name suffix on the active tab. This is the lightest background muted text may sit on. |
| text.primary | bg.raised `#1B1A1F` | 14.40 | Hovered labels, ghost-button hover |
| text.code | bg.raised | 11.70 | Hovered folder label |
| text.secondary | bg.raised | 6.90 | Waiting link-chip text, hovered folder chip |
| text.muted | bg.raised | 4.98 | Hovered muted labels |
| error | bg.raised | 7.51 | Danger button on hover |
| text.primary | bg.surface `#16151A` | 15.12 | Banner message, modal title, tooltip, waiting pill text |
| text.code | bg.surface | 12.29 | Modal file list |
| text.secondary | bg.surface | 7.25 | Banner secondary text, modal body, tooltip second line |
| text.muted | bg.surface | 5.23 | Tooltip shortcut hints |
| warn | bg.surface | 9.95 | CHANGED ON DISK, DELETED ON DISK and UNSAVED tags |
| error | bg.surface | 7.89 | Danger button text, inline save error in the modal |
| text.primary | mint.wash `#1C2620` | 12.97 | Connected chip text |
| warn | warn.wash `#2A2216` | 8.59 | Warning row text, mismatch chip text |
| text.muted | warn.wash | 4.52 | Timestamp on warning rows (passes by a small margin) |
| link | warn.wash | 9.27 | Location span on warning rows |
| error | error.wash `#241619` | 7.58 | Error row text, NOT SAVED tag, port-busy chip text |
| text.primary | error.wash | 14.52 | Save-failed banner message |
| text.secondary | error.wash | 6.96 | Save-failed banner secondary text |
| text.muted | error.wash | 5.03 | Timestamp on error rows |
| link | error.wash | 10.31 | Location span on error rows |
| primary.text `#141316` | primary.fill `#F3F1ED` | 16.41 | Primary pill (18.51 on hover `#FFFFFF`, 12.89 pressed `#DAD7D1`) |
| text.gutter `#827E88` | bg.code `#0C0B0E` | 4.94 | Line numbers |
| text.primary | bg.code | 16.34 | Hero title |
| text.primary | code.current `#1A191F` | 14.53 | Current line number |
| error | code.jump `#2A1A1D` | 7.22 | Jump-target line number |
| text.secondary | bg.code | 7.83 | Hero body |
| text.muted | bg.code | 5.66 | Hero caption "Ctrl+O", micro label |
| text.primary / text.secondary / text.muted | hero spill (worst case `#1A191B`) | 14.58 / 6.99 / 5.05 | Hero text over the arc's light spill |
| text.disabled `#5C5962` | bg.disabled `#1E1D22` | 2.44 | Disabled buttons only (exempt under WCAG 1.4.3) |

**Rules.**
- text.gutter never sits on a wash: it gives 4.39 on error.wash and 3.95 on warn.wash. Timestamps use text.muted.
- Muted text never sits on anything lighter than bg.pill.

### 3.3 Radii

- **Panels:** 0 (flush). The Output panel is the one exception: its top-left and top-right corners are 16 (the Video B sheet), and its bottom corners are 0.
- **Pills are always height / 2:**

  | Element | Height | Radius |
  |---|---|---|
  | Tab | 26 | 13 |
  | Segmented track | 26 | 13 |
  | Selected segment | 22 | 11 |
  | Link chip | 18 | 9 |
  | Folder chip | 20 | 10 |
  | "New lines" chip | 22 | 11 |
  | Inline button | 24 | 12 |
  | Hero button | 32 | 16 |
  | Waiting pill | 44 | 22 |

- **Other elements:** banner card 10, modal sheet 16, tooltip 6, tree row hover and cursor 6, file and Script glyphs 2, scrollbar handle 3, modal handle 2.

### 3.4 Spacing

- **Scale:** 4px base, with steps of 2, 4, 6, 8, 12, 16, 20 and 24.
- **Fixed heights:** status bar 24, side header 36, label row 24, legend row 24, tab strip 34, tab 26, banner 34 plus a 6 margin, Output header 28, tree row 22, Output row 18, code line 20, link chip 18, folder chip 20, inline button 24, hero button 32.
- **Padding:**
  - Side panel: 8 horizontal.
  - Tree indent: 8 + 12 per depth level.
  - Chips: 8 horizontal.
  - Buttons: 12 horizontal (hero 16).
  - Banner: 12 left, 6 right.
  - Modal: 20.
  - Tooltip: 6 x 8.
  - Output header: 16 left (clears the corner radius), 12 right.
- **Gaps:** 2 between tabs; 6 inside button and chip groups; 8 between status-bar groups; 16 before Ln/Col.
- **Gutter:** 4 marker lane + 8 + digits x char width (minimum 3 digits) + 8. The text starts 8 after the gutter, with an 8 top margin.
- **egui Style:**
  - `spacing.item_spacing = (8, 4)`
  - `spacing.interact_size.y = 22`
  - `spacing.scroll = ScrollStyle::thin()` with floating bars, `bar_width = 6`
  - `interaction.tooltip_delay = 0.5`

### 3.5 Typography

**Fonts.** No bundled fonts. Every file is read with `std::fs::read` at startup. A missing file is skipped silently and logged once.

| Family | Load order | egui family |
|---|---|---|
| UI | `C:\Windows\Fonts\segoeui.ttf`, then egui's built-in fonts | Pushed first in `FontFamily::Proportional` |
| UI semibold | `seguisb.ttf`, then `segoeui.ttf`, then egui's built-in fonts | `FontFamily::Name("semibold")` |
| Mono | `CascadiaMono.ttf`, then `CascadiaCode.ttf`, then `consola.ttf`, then egui's built-in Hack | Pushed first in `FontFamily::Monospace` |

On Windows 10 LTSC 2021, expect Consolas for code: Cascadia is usually not installed there, and Segoe UI Variable does not exist. Arrows, dots, chevrons and glyphs are painted, never taken from font glyphs.

**Sizes** (points at 100% zoom):

| Role | Size | Weight / style | Line or row |
|---|---|---|---|
| Hero title | 22 | Semibold | — |
| Modal title | 15 | Semibold | — |
| Body: tree, tabs, banner, buttons, waiting pill | 13 | Regular; button labels semibold on primary | — |
| Small: status bar, tooltips, subtitles, Output header | 12 | Regular | — |
| Caption, legend, tab suffix | 11.5 | Regular | — |
| Micro label | 10.5 | Semibold, uppercase, `extra_letter_spacing` 1.2 (hero micro label 2.4) | — |
| Code | 14 mono | Regular; comments italic (`TextFormat.italics`) | `line_height = Some(20.0)` |
| Gutter | 14 mono | Regular, same baseline as the code | 20 |
| Output | 12.5 mono | Regular | 18 |

**Minimum sizes.** Readable text is never smaller than 11.5. The 10.5 size is used only for uppercase micro labels.

**Zoom.** egui's built-in zoom (Ctrl+= / Ctrl+- / Ctrl+0) stays on.

### 3.6 Luau syntax colours

Every ratio is above 4.5:1 on every editor background. The comment colour was raised from `#928E99` to `#9A96A1` so that comments keep AA contrast on the more visible selection colour.

| Token | Hex | on bg.code `#0C0B0E` | on current line `#1A191F` | on selection `#213229` | on jump band `#2A1A1D` |
|---|---|---|---|---|---|
| Identifier / default / property | `#D7D4CF` | 13.28 | 11.81 | 9.15 | 11.24 |
| Keyword (`and break do else elseif end for function if in local not or repeat return then until while continue export type`) | `#C49BFF` | 8.86 | 7.88 | 6.10 | 7.50 |
| String (`''`, `""`, `[[ ]]`, backtick text) | `#E6C07B` | 11.39 | 10.14 | 7.85 | 9.64 |
| Number, `true`, `false`, `nil` | `#F29CC8` | 9.69 | 8.62 | 6.67 | 8.20 |
| Comment (`--`, `--[[ ]]`), italic | `#9A96A1` | 6.78 | 6.03 | 4.67 | 5.74 |
| Function name (declaration and call) | `#7FD3EA` | 11.60 | 10.32 | 7.99 | 9.82 |
| Builtin global (`game workspace script self print warn error require task math string table typeof Instance Vector3 CFrame Color3 UDim2 Enum pairs ipairs`) | `#9CC2FF` | 10.82 | 9.62 | 7.45 | 9.16 |
| Type annotation, type name, `@attribute` | `#94D6C4` | 11.85 | 10.54 | 8.16 | 10.03 |
| Operator, punctuation, interpolation braces `{ }` | `#A8A4AE` | 8.03 | 7.14 | 5.53 | 6.79 |

Non-text contrast against bg.code: selection 1.45, current line 1.12, jump band 1.18. The current line is also marked by its line number in text.primary, so it does not rely on the band alone.

**Other languages (ADR 0020).** A file coloured by an extension's grammar uses these same nine colours. The grammar's scopes are matched against a built-in class theme (`grammar.rs`, `CLASS_THEME`), the way VS Code matches a theme:

| Class | Scopes (the longest matching one wins) |
|---|---|
| Keyword | `keyword`, `storage`, `entity.name.tag`, `markup.heading`, word operators such as `keyword.operator.new` |
| String | `string`, `markup.inline.raw`, `markup.fenced_code`, `markup.underline.link` |
| Number | `constant` |
| Comment | `comment` |
| Function name | `entity.name.function`, `support.function`, `variable.function` |
| Builtin | `support`, `variable.language`, `entity.other.attribute-name`, `support.type.property-name` |
| Type | `entity.name.type`, `entity.name.class`, `entity.name.namespace`, `support.type`, `support.class` |
| Operator | `keyword.operator`, `punctuation`, `meta.brace` |
| Default | everything else, and `meta.embedded` (code inside a string) |

**With a colour theme in use** (ADR 0020 decision 8), this table and the colours above give way in the code view only: a grammar's tokens take the theme's own colours and italics; the nine classes (for Luau and for semantic colours) take the theme's colour for one scope each; and the sheet's background, foreground, current line, selection and line numbers come from the theme. A class or colour the theme does not set keeps its value from this section. The contrast figures above then no longer hold: they are the theme author's.

### 3.7 Icons (owner request, 2026-11-15)

**Why:** files, instances and completion kinds were marked by small squares, circles and diamonds. The owner asked for icons in their place.

**What they are.** AtomaCode's own line pictograms, 35 of them, in `icons.rs`.
- **Grid:** 14 × 14, with 1.3px strokes and no fills except small dots. Each is written as a path in an SVG-like notation and painted with the painter, as every glyph is (§3.5): no font, no image and no new dependency.
- **Sharpness:** an icon's corner is put on a whole pixel, and its straight lines sit on half units.
- **Original drawings.** No language's or product's logo is copied. A language is shown by a thing its name means (a moon for Lua and Luau, a gear for Rust, a snake for Python, a cup for Java), by its own punctuation (`</>`, `#`, `{ }`, `[ ]`, `>_`), or by its initials drawn in the same strokes (`JS`, `TS`, `GO`, `C`, `C+`, `C#`).
- **Colour:** each icon has a tint from the print's own tokens, so it holds on Paper and on Negative. A picture, not its colour, carries the meaning.

| Tint | Token | Icons |
|---|---|---|
| violet | glyph.module | Luau, C#, ModuleScript, class |
| blue | syn.function | Python, TypeScript, C, C++, function |
| teal | glyph.local | Go, shell, LocalScript |
| red | error | Rust, HTML, git files |
| amber | warn | JavaScript, Java, archives |
| pink | syn.number | CSS, YAML, images |
| indigo | glyph.script | Script |
| purple | syn.keyword | keyword |
| ink | text.secondary | JSON, TOML, Markdown, variable, snippet |
| dim ink | text.gutter | folders, plain files, lock files, settings files, other instances, words |

**Files** get their icon from their name: `.git…` files first, then the ending.

| Icon | Picture | Files |
|---|---|---|
| Folder, open folder | a tabbed folder; with its front tilted when open | folders |
| File | a page with a folded corner and two lines | anything else |
| Luau | a crescent moon | `.luau` `.lua` |
| Rust | a gear | `.rs` |
| Python | a snake: an S with a head | `.py` `.pyi` `.pyw` |
| JavaScript, TypeScript, Go | `JS`, `TS`, `GO` | `.js` `.mjs` `.cjs` `.jsx`; `.ts` `.mts` `.cts` `.tsx`; `.go` |
| C, C++, C# | `C`, `C+`, `C#` | `.c` `.h`; `.cpp` `.cc` `.cxx` `.hpp` `.hh` `.hxx` `.cu`; `.cs` |
| Java | a steaming cup | `.java` |
| HTML | `</>` | `.html` `.htm` |
| CSS | `#` | `.css` `.scss` `.less` |
| JSON | `{ }` | `.json` `.jsonc` `.json5` |
| YAML | an indented list | `.yaml` `.yml` |
| TOML | `[ ]` around a dot | `.toml` |
| Markdown | an M and an arrow down | `.md` `.markdown` |
| Shell | a prompt, `>_` | `.sh` `.bash` `.zsh` `.fish` `.ps1` `.psm1` `.bat` `.cmd` |
| Image | a framed picture: hills and a sun | `.png` `.jpg` `.jpeg` `.gif` `.webp` `.bmp` `.ico` `.icns` `.svg` |
| Lock | a padlock | `.lock` |
| Git | a branch | names that start with `.git` |
| Config | three sliders | `.ini` `.cfg` `.conf` `.env` `.editorconfig` `.properties` |
| Archive | a box with a lid | `.zip` `.vsix` `.tar` `.gz` `.7z` `.rar` |

**Instances** (§4.8): Script is a page with a prompt; LocalScript a screen; ModuleScript layers; a container a folder; any other instance a block.

**Completion and symbol kinds** (§4.28): a function is brackets around a dot; a variable, field or constant a tag; a class, module or struct layers; a keyword a key; a snippet a sheet with a corner cut; anything else three lines.

**Not redrawn:** the side switch's five view icons, the toolbar and status-bar icons, chevrons, the close cross, and the warning triangle and error circle of Output and Problems. They were line drawings or status marks already.

---

## 4. Components

### Shared painters

Five shared painters (about 6 custom painters in total) cover all decoration:

1. `pill(ui, label, Kind, Size) -> Response`: one helper for every button.
2. `perimeter_strip(points, colours, width, feather)`: a mesh along a sampled rounded-rect path. It draws the connect beam and the metal ring.
3. `arc(painter, centre_x, base_y, width, sag, stroke, peak_alpha, spill_h, spill_alpha)`: the tab-strip arc and both hero arcs.
4. `orb(painter, centre, diameter, n_dots, angle, colour, alpha_range)`: a Fibonacci-sphere orb.
5. `micro_label(text, colour) -> LayoutJob`.

Meshes get no automatic anti-aliasing. Every mesh edge therefore carries an extra 1px alpha-0 feather vertex ring.

### 4.1 App shell, panels and Visuals

**Visual.** Flush panels separated by 1px `#232126` hairlines. There are no gaps, shadows or cards at panel level.

**egui notes** (written for 0.36; AtomaCode is on 0.37 since roadmap M2a).
- **Visuals:**
  - `dark_mode = true`, `panel_fill = #0F0E11`, `window_fill = #16151A`, `extreme_bg_color = #0C0B0E`, `code_bg_color = #0C0B0E`, `faint_bg_color = #1B1A1F`
  - `selection.bg_fill = #213229`
  - `text_cursor = TextCursorStyle { stroke: Stroke::new(2.0, #7EDCAA), blink: false, .. }`
  - `widgets.noninteractive.bg_stroke = Stroke::new(1.0, #232126)` (panel separators)
  - `hyperlink_color = #7FD3EA`, `window_stroke = #34323A`, `window_corner_radius = 16`
  - shadows: offset [0, 12], blur 32, `#00000099`
- **Clear colour:** `App::clear_color` returns `#0C0B0E`.
- **App and panel types (verified in egui/eframe 0.36.2):**
  - The app implements `eframe::App::ui(&mut self, ui: &mut egui::Ui, frame)`.
  - Side and bottom panels are `egui::Panel::left(id)` / `egui::Panel::bottom(id)` with `.resizable(true).default_size(..)`, shown with `.show(ui, ..)`.
  - The centre is `egui::CentralPanel::default().show(ui, ..)`.
- **Shortcuts:** global shortcuts are consumed at the top of `update()` with `ctx.input_mut(|i| i.consume_shortcut(..))`, before any panel is drawn, so the code view cannot swallow them.
- **Close handling:** handled through `i.viewport().close_requested()` (see 4.19).

### 4.2 Status bar

**Visual.**
- 24px, bg.panel, 1px top hairline, 8px horizontal padding.
- Left to right: folder chip, 8px, link chip, 16px, message slot.
- Right: `Ln {l}, Col {c}` in 12px text.secondary, shown only while a file is active.

**Message slot.**
- 12px. Text.muted for information, error colour for errors.
- One message at a time; a new message replaces the old one.
- It clears after 3 s (information) or 4 s (errors), with no fade.
- One line, ending where the right side (the file's facts, Ln/Col, the panel toggles) starts. A longer message is cut with `…`; hovering it shows the whole (2026-11-16: before, a long message ran under the right side).

**egui notes.**
- Message expiry is one `ctx.request_repaint_after(Duration)` call, with no animation loop.
- Ln/Col comes from the head of the primary selection in the buffer model. It is converted from a rope char index to a 1-based line and column (in chars) once per frame.

### 4.3 Folder chip (status bar)

**Visual.**
- 20px tall, radius 10, 6px padding.
- A painted 10x8 folder outline (1.2px, text.gutter), a 6px gap, then the folder name in 12px text.secondary.
- With no folder open it shows `No folder` in text.muted.
- Hover: fill bg.raised.
- Tooltip:
  - folder open: `{full path}`, then `Open another folder (Ctrl+O)`;
  - no folder: `Open folder (Ctrl+O)`.

**Action.** Click opens the folder picker.

**egui notes.**
- `allocate_exact_size(Sense::click())`, painter calls, `on_hover_text`.
- The native folder dialog uses `rfd` 0.15, which the approved plan already includes **(plan)**.

### 4.4 rustudio link chip

**Visual.**
- 18px tall, radius 9, 8px horizontal padding.
- An 8px glyph slot, 6px gap, then 12px text.

| State | Fill / border | Glyph | Text (colour) |
|---|---|---|---|
| Waiting | `#1B1A1F` / `#34323A` | Static dotted ring: 8 dots of r 0.8px on a 3.5px circle, `#827E88`. Reads as hollow. | `Waiting for rustudio` (text.secondary, 6.90) |
| Connected | `#1C2620` / mint at 35% | Solid 6px dot `#8BD7B6` | `rustudio · {project}` (text.primary, 12.97) |
| Project mismatch | `#2A2216` / `#5A4524` | Solid 6px dot `#E9B864` | `Project mismatch · {other}` (warn, 8.59) |
| Port busy | `#241619` / `#482A2D` | Solid 6px dot `#F0918A` | `Port {port} busy · Retry` (error, 7.58) |

**Connect beam.** On the transition into Connected, one lap runs around the chip border:
- a 1.5px core plus a 4px glow at 25% alpha;
- the tail covers 35% of the perimeter, coloured mint → `#5ED6E8` → `#8A6CFF` → `#E255C8` → alpha 0;
- the head position is `cubic_out(t) * P`, with `t = (now - connected_at) / 0.9 s`.

**Port-busy state.** Only in this state is the chip interactive. It is focusable and shows `CursorIcon::PointingHand`. Click, Enter or Space retries the socket bind.

**egui notes.**
- Painted with `rect_filled`, `rect_stroke(StrokeKind::Inside)`, `circle_filled` and `text`.
- The perimeter is sampled every 2px, about 160 points for a 150x18 chip. It is cached per chip size and drawn as one feathered Mesh strip (about 640 vertices), never as separate line segments.
- Call `ctx.request_repaint()` only while `t < 1`. After that nothing extra is painted.
- If the window is unfocused when the link connects, the lap is skipped.
- The same widget is reused in the Output header in the mismatch state.

### 4.5 Segmented switch: Files | Instances

**Visual.**
- Track: panel width minus 16, 26px tall, radius 13, fill `#141316`, 1px `#232126` inside. Two equal segments.
- Selected pill: inset 2px, 22px tall, radius 11, fill `#232227`, 1px `#34323A`. Its label is 13px semibold text.primary.
- Unselected label: 13px regular text.secondary; text.primary on hover.
- Focus: 1.5px mint ring at 70% alpha around the track, offset 2px.

**egui notes.**
- `p = ctx.animate_bool_with_time_and_easing(id, instances_selected, 0.16, emath::easing::cubic_out)`.
- The leading edge is at `lerp(from, to, p)`. The trailing edge lags by `6 * sin(π p)` px, which gives a stretch of up to 6px.
- One `ui.interact` per half. Left and Right switch when the track has focus.

**M2b (ADR 0008): the icon switch.**
- N equal segments, one per shipped side view (§2, Layout v2). Each holds a centred 14px painted glyph, with no text.
- Glyph colour: text.primary when selected, text.secondary otherwise, text.primary on hover. The selected pill, track, stretch and focus ring are unchanged.
- Tooltip on each segment: the view name and its shortcut, for example `Search (Ctrl+Shift+F)`.
- The view's name shows in the label row under the switch, as a micro label: `FILES`, `INSTANCES`, `SEARCH`. In Files the folder name follows it, after ` · `; in Instances, the sourcemap's root name.
- `paint::segmented` takes a slice of N segments instead of `[&str; 2]`. The stretch math is unchanged, with the step width being `track / N`.

**In the header band (owner request, 2026-11-14).** The icon switch replaces the `AtomaCode` wordmark in the header's left slot, which is as wide as the side panel (220px while the panel is hidden). The side panel has no header row of its own any more: it starts with the label row, and its view gains 36px.
- **Slot:** the 26px mark at 12px from the left; then the track, 26px tall, from 12px after the mark to 10px before the slot's right edge, centred on the mark.
- **Segments:** Files, Instances, Search, Source control, Extensions.
- **A click on the icon of the view on screen hides the side panel.** Any other click shows the panel with that view. So the switch also opens a hidden panel, as an activity bar does.
- **While the panel is hidden,** no segment has the selected pill or the primary colour; hover still lights a glyph.
- **Left and Right** on the focused track switch the view and show the panel.
- The name stays in the window title and on the "No folder" hero.

### 4.6 Micro label

**Visual.**
- 10.5px Segoe UI Semibold, uppercase (converted in Rust before layout), `extra_letter_spacing` 1.2.
- Default colour text.muted. Tags use their state colour: mint, warn or error.

**egui notes.** A single-section `LayoutJob` with `TextFormat { font_id: FontId::new(10.5, FontFamily::Name("semibold".into())), extra_letter_spacing: 1.2, .. }`, painted with `painter.galley`.

### 4.7 Tree rows (Files tab)

**Row layout.**
- 22px tall, 13px text, left padding 8 + 12 per depth level.
- Chevron box 12px: a 6x3.5 chevron of 1.5px text.gutter lines, pointing right, rotated 90° when expanded, with no animation.
- Glyph slot 14px, 6px gap, then the label.
- Indent guides: 1px `#1E1D21` per depth level.

**Labels.**
- Folders: text.code.
- Files: text.secondary.
- The file shown in the active tab: text.primary.
- `.git` and `node_modules`, and every row inside them: text.muted (amended 2026-11-16, user study item B5), unless the row is the active tab's file.
- Long names are cut at the end with `…`. The tooltip shows the relative path.
- **Left out:** rows that `[files] exclude` matches (default `**/.git`; Settings › Files, §4.36) are not listed.

**Row states.**
- Hover: bg.raised, inset 4px left and right, radius 6.
- Keyboard cursor: bg.pill, radius 6.
- Tree focused: the cursor row also gets a 1.5px mint 70% ring.
- Dirty file: a 5px text.primary dot 10px from the right edge.

**File and folder icons** (§3.7, since 2026-11-15): a 14px pictogram in the glyph slot, by the file's name; a folder has the folder icon, open while its row is expanded. Before, a file had a 7px square (violet for Luau, outlined for JSON, grey otherwise) and a folder had nothing.

**egui notes.**
- Flatten the visible nodes into `Vec<RowRef>` when expansion or the tree changes.
- Draw with `ScrollArea::vertical().show_rows(ui, 22.0, len, ..)`. Each row is `allocate_exact_size(vec2(w, 22), Sense::click())`, and the painter draws the fill, chevron, glyph and text.
- Do not use `CollapsingHeader`.

### 4.8 Instance rows, class glyphs and legend (Instances tab)

**Rows.** Same metrics as 4.7. The label row shows the sourcemap root `name` as a micro label.

**Class icons** (14px, §3.7, since 2026-11-15). The picture carries the meaning; colour is secondary. Before, they were a square, a circle, a diamond, an outlined square and a dot.

| Class | Icon | Colour | Label | Clickable |
|---|---|---|---|---|
| Script | A page with a prompt: code that runs on the server | glyph.script | text.secondary | Yes: opens or activates the .luau tab |
| LocalScript | A screen with a prompt: code that runs on the player's machine | glyph.local | text.secondary | Yes |
| ModuleScript | Layers: code that others take from | glyph.module | text.secondary | Yes |
| Service, Folder, Model (containers) | A folder | text.gutter | text.code | Expands only |
| Any other class | A block | text.gutter | text.muted | No |

**Tooltips.**
- Script rows: `{Instance.Path} · {ClassName}`, then `{relative file path}`. PointingHand cursor.
- Inert rows: `{ClassName}`.

**Legend row.**
- Pinned to the bottom of the Instances tab, with a 1px top hairline.
- The four class icons at 14px, each followed by its 11.5px text.muted label: `Script`, `Local`, `Module`, `Folder`.
- `ui.horizontal_wrapped`, so it wraps to a second line (44px) when the panel is narrower than about 232px of content.

**egui notes.** Same as 4.7. Map `className` with a small `match`. No icon font.

### 4.9 Tab strip, tab pills and screen arc

**Strip.**
- 34px, bg.panel, 1px bottom hairline.
- Horizontal `ScrollArea` with `scroll_bar_visibility(AlwaysHidden)` and mouse-wheel scrolling.
- The active tab is scrolled into view when it becomes active.

**Tab pill.**
- 26px tall, radius 13, padding 10 left / 6 right, 13px label.
- Width is the text width + 32, clamped to 88–220. Long names are cut in the middle with `…`.

| State | Fill / border | Label |
|---|---|---|
| Inactive | No fill; hover fill bg.raised | text.secondary |
| Active | bg.pill, 1px `#34323A` | text.primary |
| Active, editor has keyboard focus | Border becomes mint at 45% | text.primary |

- **Duplicate names:** a parent-folder suffix in 11.5px text.muted, for example `init.luau  Shared`.
- **Tooltip:** the path relative to the open folder; a file outside it (such as the user settings) shows its full path.
- **Middle-click:** closes the tab.

**Right slot** (16x16). The first matching rule wins:

1. Pointer over the tab: × (two 1.2px text.secondary lines, 8px long). When the pointer is over the slot itself, a 16px `#2C2B2E` disc appears behind it and the × turns text.primary.
2. Pending disk event: amber ring, 7px, 1.4px `#E9B864`. It replaces the dirty dot.
3. Dirty: 6px text.primary dot.
4. Just saved: 9px mint check (1.5px), held 400 ms, then a 300 ms fade.
5. Active and clean: ×.
6. Inactive and clean: empty.

**Screen arc.**
- A static 1px `#F3F1ED` arc on the strip's bottom edge. It runs from strip.left + 24 to strip.right − 24.
- Its endpoints sit on the hairline; its centre is 3px higher (sag 3), in the 4px space under the pills.
- Alpha is `0.45 * sin(πt)^1.5`. No glow, and nothing is drawn over the code.
- It is visible whenever the tab strip is (a folder is open).

**egui notes.**
- Each tab is `allocate_exact_size(Sense::click())`, with `ui.interact` on the slot rect for close.
- The arc uses `arc()`: 64 segments, ±0.5px core vertices plus alpha-0 feather vertices at ±1.5px.
- It is painted with the frame and never requests a repaint.

### 4.10 Banner: changed on disk, deleted on disk, save failed

**Visual.**
- The card sits in the 40px slot: 6px margin at the top, left and right; card 34px tall.
- Radius 10, fill bg.surface, 1px `#34323A` inside, top rim light.
- Content, centred vertically, left to right:
  - a micro tag, then 10px;
  - the message in 13px text.primary, then 8px;
  - optional secondary text in 13px text.secondary;
  - flexible space;
  - two 24px pills, 6px apart.
- The right-hand button is always the safe default.

| Variant | Tag | Message | Left button | Right button |
|---|---|---|---|---|
| Changed, buffer dirty | `CHANGED ON DISK` (warn) | `{name} changed on disk.` + `You have unsaved edits.` | `Reload and discard` (danger outlined) | `Keep mine` (primary) |
| Deleted on disk | `DELETED ON DISK` (warn) | `{name} was deleted on disk.` | `Close tab` (outlined) | `Keep mine` (primary) |
| Save failed | `NOT SAVED` (error) | `Couldn't save {name}: {os error}` + `Your edits are still here.` | — | `Retry` (primary), then a 20px ghost × to dismiss |

The save-failed variant uses fill `#241619` and border `#482A2D`.

**No banner for a clean buffer (plan).** When a clean buffer's file changes on disk, the buffer reloads silently, and the status bar shows `Reloaded {name} from disk`. rustudio writes a script's file every time it is edited in rustudio, so a banner on clean buffers would appear constantly.

**Behaviour.**
- The banner shows only for the active buffer. Background tabs show only the amber ring.
- When the banner appears, the slot height appears at once and the content fades in. Dismissal is instant.
- Alt+R and Alt+K work while the banner is visible. Enter and Space act only on a focused banner button, never globally, because Enter in the editor must insert a newline.
- A save that finds the file changed or gone, reported or not, shows the banner too, and asks in the conflict sheet (§4.19) instead of writing (ADR 0007 decision 5, amended 2026-11-16). `Keep mine` resolves the change: the next Ctrl+S writes without asking. `Retry` on a file that changed meanwhile writes nothing and shows CHANGED ON DISK instead.

**egui notes.**
- `Frame` painted manually: `rect_filled`, `rect_stroke(StrokeKind::Inside)`, and a `line_segment` for the rim light.
- `opacity = ctx.animate_bool_with_time_and_easing(id, visible, 0.15, cubic_out)`, applied with `ui.multiply_opacity`.
- Pills use `pill()`.

### 4.11 Pill buttons

| Kind | Fill | Border | Text | Hover | Pressed |
|---|---|---|---|---|---|
| Primary | `#F3F1ED` | — | `#141316` semibold 13 | fill `#FFFFFF` | fill `#DAD7D1` |
| Outlined | none | 1px `#34323A` | text.primary 13 | fill bg.raised | fill bg.pill |
| Danger outlined | none | 1px `#34323A` | error 13 | fill bg.raised | fill bg.pill |
| Ghost | none | — | text.secondary 13 | fill bg.raised, text text.primary | fill bg.pill |
| Disabled | `#1E1D22` | — | `#5C5962` | none | none |

**Sizes.** Inline: 24px tall, radius 12, padding 12. Hero: 32px tall, radius 16, padding 16.

**Focus.** 1.5px mint ring at 70% alpha, offset 2px.

**Rule.** At most one primary pill per surface.

**egui notes.**
- Hover and pressed colours change instantly; there is no fade.
- `pill()` uses `allocate_exact_size(Sense::click())`. It picks colours from `hovered()` / `is_pointer_button_down_on()` and draws the ring when `has_focus()`.
- No `egui::Button` styling.

### 4.12 Code view: gutter and Luau code widget

The code view is a custom widget on a rope (ADR 0006), not `TextEdit`. The buffer model (rope, `ChangeSet` edits, selections, undo) lives in `buffer.rs` and has no egui dependency. The widget lives in `code_view.rs`.

**Visual.**
- Background bg.code.
- Code is 14px mono with a 20px line height (both follow `[editor] font_size`, ADR 0023). No indent guides or breadcrumbs, and no motion of any kind.
- **Soft wrap** (`[editor] wrap`, ADR 0006 amended 2026-11-15): a long line goes on in the rows below at the view's width, at word breaks; its number is on its first row, and its bands (current line, jump, stopped line, git bar) cover all its rows. No horizontal scroll bar. A line over 10,000 chars breaks every N chars instead, N being as many advances of `0` as fit (ADR 0006 amended 2026-11-16).
- **Very long lines** (over 10,000 chars, ADR 0006 amended 2026-11-16): look like any other line. Only their part on screen is laid out; each char sits in a cell one advance of `0` wide, at its column times the advance: a tab is drawn as a space, a wider char (CJK, an emoji) shrunk to the cell, a narrower one with a gap after it, and a combining mark on its base, with an empty cell after it (ADR 0006, second amendment of 2026-11-16). Over 20,000 bytes a line is drawn plain in every language, and a line over 10,000 chars gets no semantic colours.
- **Minimap** (`[editor] minimap`): 96px at the right edge, bg.code, a 1px line.hairline on its left. Each row is 2px tall; each char 1px wide in its token's colour at 75%, gaps for spaces. The rows on screen are under a band of text.primary at 8%. A press or a drag scrolls the view to that place.
- Caret: 2px mint, no blink.
- Selection: `#213229`.
- Current line: a `#1A191F` band across the full viewport width, gutter included, while the editor has focus. With the editor unfocused there is no band, and the current line number stays text.primary.
- Line numbers: 14px mono, right-aligned, text.gutter (4.94). The current line number is text.primary.
- Jump target:
  - band `#2A1A1D` across the full width;
  - line number in error colour (7.22);
  - 3px error bar in the 4px marker lane at the gutter's left edge.
- Scrollbars: floating, 6px, handle `#2C2B2E`, hover `#3C393D`, radius 3.

**egui notes.**

1. **Scroll area and widget.**
   - Use one `ScrollArea::both().id_salt("code").auto_shrink([false; 2]).show_viewport(..)` with no frame.
   - The text origin sits at `(gutter_w + 8, 8)` inside the content: the same margins as before.
   - Content height is `line_count * 20 + 16`.
   - Content width is the longest line's char count times the mono advance, plus the gutter and margins. Cache it per buffer revision. This is an estimate for monospace text; tabs and wide characters can exceed it.
   - Only lines that intersect the viewport rect are laid out and painted. Of a line over 10,000 chars, only its slice on screen (cut at multiples of 1,024 chars, 512 to 1,536 beyond each side; wrapped, the rows on screen and one more each way), and its positions are kept from the slice's start, added to the screen's in `f64` (ADR 0006, amended 2026-11-16).
   - Focus: the widget allocates its rect with `Sense::click_and_drag()`. While focused it keeps Tab, the arrow keys and Esc handling, as `TextEdit::lock_focus(true)` did, through `Memory::set_focus_lock_filter`.
2. **Pinned gutter.** Paint the gutter after the lines, pinned to the viewport's left edge: an opaque `#0C0B0E` rect over `[clip.left, clip.left + gutter_w]`, then the numbers for the visible lines. Text scrolled sideways slides under the gutter. Do not lay the gutter out beside the text inside the scroll area, or it scrolls away horizontally.
3. **Bands.** Paint the current-line, selection and jump bands before each visible line's text. They come from the model's selections and jump line. The widget paints in order, so no `Shape::Noop` reservation is needed.
4. **One row per visible line.** Wrap must stay off, so there is exactly one row per line that isn't folded away. The gutter, the bands and hit-testing go through the row map (ADR 0006, amendment 2026-11-13; folding in §4.29).
5. **Highlighting and layout.**
   - `luau::lex_line` lexes one line at a time, carrying a `LexState` to the next line. The view caches lexed lines and drops the cache from the first changed line (`Document::take_changed_from`). It re-lexes lazily, only up to the last visible line (ADR 0006, amended decision 7).
   - Each visible line gets a `LayoutJob` built from its rope slice and its cached spans, with `line_height = Some(20.0)` and `italics` for comments.
   - egui's galley cache keeps the galleys, keyed by the job, which includes the text, formats and font. Never tokenize, lay out or hash the whole text on every frame, nor the whole of a line over 10,000 chars: a line over 20,000 bytes is neither lexed nor hashed.
6. **Jump.**
   - Set the primary selection to the target position in the buffer model, and request focus with `ctx.memory_mut(|m| m.request_focus(id))`.
   - Scroll instantly with `vertical_scroll_offset((line - 1) * 20 + 8 - (view_h - 20) / 2)` on the next frame. There is no scroll animation.
7. **Input.** The widget reads egui `Event`s itself: `Text`, `Key`, `Copy`, `Cut`, `Paste` and `Ime`. It sets `PlatformOutput.ime` while it has focus. Every change becomes a `ChangeSet` applied through the buffer model.

### 4.13 Output panel, header and live edge

**Container.**
- Bottom panel `output`, resizable, 180px default, height range 96 to 0.6 x client height, frame `Frame::NONE`.
- Paint the panel rect in bg.code. Then paint a rounded rect in bg.panel with `CornerRadius { nw: 16, ne: 16, sw: 0, se: 0 }`.
- The top edge is a 1px `#232126` path: corner arc, straight line, corner arc. It does not double the side or bottom hairlines.

**Header** (28px).
- At x = 16: the micro label `OUTPUT` in text.muted, then 8px, then the state tag, then 8px, then a 12px subtitle.
- Right side: counts in 12px, 12px from the right edge.

| Link state | Tag | Subtitle |
|---|---|---|
| Connected | `LIVE` (mint) | `{project}` (text.secondary) |
| Waiting | `OFFLINE` (text.muted) | `rustudio not connected` (text.muted) |
| Port busy | `OFFLINE` (text.muted) | `port {port} busy` (error) |
| Mismatch | The amber link chip from 4.4, in place of the tag and subtitle | — |

**M4 (ADR 0009): channels.**
- Output has one channel per source, each with its own rows, counts, cap and scroll: `rustudio` and `AtomaCode`. From M5 and M6 there will also be one channel per agent and per language server.
- After the `OUTPUT` micro label and 8px comes the channel chip: 18px tall, bg.raised with a 1px `#34323A` border, a down chevron, and the channel name in 12px text.secondary. Its hover fill is bg.pill. A click opens a menu of channels.
- Only the rustudio channel shows the link tag, the subtitle, the live edge and the link empty states.
- **The AtomaCode channel** holds settings problems and AtomaCode's own errors. Every row is also appended to `logs/atomacode.log` in the state folder, as `{UTC time} {level} {text}`. Past 5 MB the file moves to `atomacode.1.log`.
  - When empty, it shows `Nothing from AtomaCode yet` (13px text.primary) and, under it, `Settings problems and messages from the programs AtomaCode runs show here.` (12px text.muted).
- F8 and Ctrl+Shift+U act on the channel that is shown.

**M2b (ADR 0008): bottom tabs.**
- The container becomes the bottom panel. The header starts with one micro label per shipped tab, 16px apart, from x = 16: `OUTPUT`, then later `PROBLEMS`, `TERMINAL` and `DEBUG`.
- The selected tab is text.primary with a 2px mint underline (12px wide, centred, at the header's bottom edge). The others are text.muted, and text.secondary on hover.
- Each label is a click target 28px tall. Left and Right move between tabs while the header has focus.
- After the tab labels and a 16px gap, the selected tab draws the rest of the header. For Output, that is the state tag, subtitle and counts below.
- With only Output shipped (M2b), the header looks as it does today.

**Counts.**
- Format: `{w} warning(s) · {e} error(s)`, for example `0 warnings · 0 errors` or `1 warning · 3 errors`.
- Each part is text.muted at zero, warn or error colour above zero.
- The counts are integers, updated when lines arrive and when lines are dropped by the cap. There is no per-frame scan.

**Live edge** (Connected only).
- A 1px mint line along the straight top segment, alpha 0 at the ends and 0.5 at the centre (a 6-vertex mesh).
- Below it, a 10px mint spill quad from 6% alpha to 0.
- Static. It is painted only while connected and never animates.

### 4.14 Output rows and separator rows

**Rows.** 18px tall, 12.5px mono. Columns:
- 8px padding;
- a 64px time column (`12:04:31`, text.muted);
- a 14px level-glyph slot;
- the message.

| Level | Glyph (painted, 7px) | Row fill | Message colour |
|---|---|---|---|
| Info | None | None | text.code (13.02) |
| Warning | Filled triangle `#E9B864` | `#2A2216` | warn (8.59) |
| Error | Filled circle `#F0918A` | `#241619` | error (7.58) |

**Locations.**
- The location span (for example `ServerScriptService.Main:12` or `src/server/Main.server.luau:12`) is drawn in link colour.
- A resolvable location makes the row clickable. On hover: PointingHand cursor, the span is underlined, and the tooltip reads `Open {path}:{line}`. Row fills do not change on hover.
- Rows with no resolvable location get no link styling.

**Last-jumped row.** Keeps its fill and gains a 2px mint bar at x = 0, until another jump.

**Separator rows.** A centred micro label between 1px `#232126` rules:
- `RUSTUDIO CONNECTED · {PROJECT} · {hh:mm:ss}` in mint;
- `RUSTUDIO DISCONNECTED · {hh:mm:ss}` in text.muted.

**Cap row.** When the 10,000-line cap first drops lines, row 1 becomes `OLDER LINES REMOVED · KEEPS THE LAST 10,000` in text.muted.

**egui notes.**
- `ScrollArea::both().stick_to_bottom(true).show_rows(ui, 18.0, n, ..)` over a `VecDeque<Line>` capped at 10,000. This is a shortcut: revisit the cap after measuring memory.
- Each line's `LayoutJob` is built once when it arrives, with time, message and location as separate sections. Its location is parsed at the same time into `Option<(PathBuf, line, col)>`, resolving instance paths through the sourcemap map. Prefer structured file and line fields from the link protocol over regex.
- The socket reader thread pushes lines to a channel and calls `ctx.request_repaint_after(50 ms)`, so line updates repaint at most about 20 times a second. The UI thread drains the channel once per frame.

### 4.15 "New lines" chip

**Visual.**
- 22px tall, radius 11, fill bg.pill, 1px `#34323A`.
- 12px text.primary `{n} new lines`, then a painted 8px down chevron (1.5px text.secondary).
- Placed 8px from the bottom-right of the Output body.
- Shown only when the view is scrolled up and `n > 0`.

**Action.** Click or End scrolls to the bottom and resumes following new lines.

**egui notes.**
- Painted on the Output painter after the rows.
- "At bottom" is detected from the ScrollArea output offset compared with the content size.
- Opacity uses `animate_bool_with_time(id, show, 0.12)`.

### 4.16 Dotted orb: waiting pill and loading row

**Waiting pill** (Output empty state while waiting).
- 44px tall, radius 22, fill bg.surface, 1px `#232126`, padding 8 left / 18 right.
- A 28px orb: 90 dots, radius 0.7–1.2px and alpha 0.25–0.85 by depth, `#D7D4CF`.
- 10px gap, then `Waiting for rustudio` in 13px semibold text.primary.
- No text shimmer.

**Loading row** (top of the tree area).
- A 14px orb: 24 dots, 0.6–1.0px, alpha 0.35–1.0, text.secondary.
- 8px gap, then the text in 12px text.secondary.
- Shown only after a load has taken 150 ms.

**egui notes.**
- Precompute a unit Fibonacci sphere. Rotate it about Y by θ with a fixed 20° tilt about X, project it orthographically, and draw `circle_filled` per dot.
- θ advances only as described in section 6.
- One renderer serves both sizes; there is no ribbed variant.

### 4.17 Empty-state hero and metal ring

**No-folder hero.** A column centred in the code view:

1. Arc: width `min(60% of view, 520px)`, sag 22, 1.5px `#F3F1ED`, peak alpha 0.8, a 6px glow pass at 10%, and a 40px spill below at 6% fading to 0 with `sin(πt)` horizontal falloff.
2. 18px below: micro label `ATOMACODE`, spacing 2.4.
3. 12px below: title, 22px semibold.
4. 6px below: body, 13px text.secondary, max width 360.
5. 20px below: hero primary pill `Open folder`.
6. 8px below: caption `Ctrl+O`, 11.5px text.muted.

**Metal ring.**
- 1.5px, offset 2px outside the pill outline.
- An annulus mesh sampled every 3px, with per-vertex colour from an angular ramp (`#FFFFFF` → `#B9B6BE` → `#5A5760` → `#F3F1ED`, two cycles) at `angle + φ`.
- φ is static. Each hover-enter adds 90° over 500 ms.

**Folder-open, no-file hero.**
- Arc width `min(40%, 360px)`, sag 12, 1px stroke, peak alpha 0.5, a 24px spill at 4%, no glow pass.
- Micro label: the folder name in uppercase. Title and body per section 5. No button.
- The tab strip stays visible and empty.

**egui notes.** Both heroes and the tab-strip arc use one `arc()` helper. Text is `painter.text` / `painter.galley` in a fixed-width rect. Nothing animates except the hover rotation.

### 4.18 Tooltip

- Fill bg.surface, 1px `#34323A`, radius 6, padding 6x8, shadow.
- 12px: the first line in text.primary, extra lines in text.secondary, shortcut hints in text.muted.
- Max width 320. Delay 500 ms.

### 4.19 Unsaved-changes sheet (modal)

**Visual.**
- Backdrop `#000000` at 55%.
- Sheet 420px wide, radius 16, fill bg.surface, 1px `#34323A`, top rim light, shadow [0, 12] blur 32 at 60%, padding 20.
- A 36x4 handle in `#3C393D`, centred 8px from the top. It is decorative only.
- Content, top to bottom:
  - tag `UNSAVED` (warn);
  - 8px, then the title in 15px semibold text.primary;
  - 8px, then the body in 13px text.secondary;
  - for a quit, a file list in 13px text.code: at most 6 names, then `and {k} more`;
  - 20px, then right-aligned buttons 6px apart: `Cancel` (ghost), `Don't save` (outlined), `Save` or `Save all` (primary).
- A failed save inside the sheet adds `Couldn't save: {os error}` in 12px error colour after that file's name, and the sheet stays open.

**egui notes.**
- `egui::Modal::new(id).frame(..).area(Area::new(id).anchor(Align2::CENTER_BOTTOM, [0.0, -96.0]))`.
- `Modal::area` exists in 0.36 and 0.37; the sheet uses it with `Modal::default_area`.
- Window close: with hot exit on (the default, §4.22) quitting never opens the sheet. With `hot_exit = false`, in a window whose folder another AtomaCode window holds (§4.22), or if the session can't be written, `close_requested()` with dirty buffers sends `ViewportCommand::CancelClose` and opens the sheet. After `Save all` succeeds, or after `Don't save`, send `ViewportCommand::Close`.

**The conflict sheet** (added 2026-11-16, ADR 0007 decision 5 amended; `app::conflict_sheet`). A save the disk check stopped asks in the same frame as the confirmations (`sheet_with`: 380px, anchored 96px above the bottom centre, backdrop black at 55%), with the tag `CHANGED ON DISK` (warn). Buttons are right-aligned, 6px apart, read from the left:
- One file changed: title `{name} changed on disk since you started editing it.`, body `Nothing was saved. Overwrite writes your version over the disk's; Reload and discard takes the disk's and drops your edits.`; `Cancel` (ghost), `Compare` (outlined), `Reload and discard` (outlined), `Overwrite` (danger outlined).
- One file deleted: title `{name} was deleted on disk.`, body `Overwrite recreates it with your version.`; `Cancel`, `Overwrite` (danger outlined).
- Save all, or the quit sheet's Save: title `{n} files changed on disk since you started editing them.` (or the one-file title, `was deleted on disk.` for one deleted file), body `Nothing was saved. Overwrite all writes your versions over the disk's.`, the file list as for a quit with `(deleted)` after a deleted one; `Cancel`, `Save the others` (outlined, only when other files are unsaved), `Overwrite all` (danger outlined).
- The tag reads `DELETED ON DISK` when every file in the sheet was deleted.
- Enter answers nothing; Esc or a click outside is `Cancel`. Raised from the agent window, it is drawn there (§4.35) while that window is open.
- It is modal for keys too (amended 2026-11-16): no shortcut runs while it is up. A second save that meets a change while it is up doesn't replace it; the status bar says `Answer the question about {name} first` (error). The window's close button cancels the close and opens no quit sheet over it; with hot exit on the close goes on.
- `Compare` swaps the sheet for the `Diff against HEAD` window (§4.31), titled `{name}: on disk against your edits`: the unified diff of the disk's text (`-`) against the buffer (`+`), line ends ignored, under right-aligned `Cancel`, `Reload and discard` and `Overwrite`. Its × or Esc is `Cancel`.
- After `Overwrite` or `Reload and discard`, what the save was for goes on: the save, Save all, the quit, closing the tab, or the run. `Cancel` on a run says `Not run: {name} changed on disk` (error).

### 4.20 Command palette

Added 2026-11-12. One command registry (`commands.rs`) holds every command's title and shortcuts. The §7 shortcuts and the palette both run from it.

**Visual.**
- A modal 560px wide (plus 8px padding), anchored 64px below the top centre. Fill bg.surface, 1px `#34323A`, radius 12, the modal shadow. The backdrop is black at 24%.
- A single-line field with the hint `Type a command`, then up to 12 rows of 28px with 4px gaps.
- Each row has the command title at 13px and its first shortcut right-aligned at 12px in text.muted.
  - Characters that match the query are semibold text.primary; the rest are text.secondary.
  - The selected row has a bg.pill fill, radius 6.
- With no match: `No matching commands` in text.muted.

**Behaviour.**
- Ctrl+Shift+P opens the palette with an empty query, which lists every command in registry order.
- Typing filters by a fuzzy subsequence match, case-insensitive. Consecutive characters and word starts rank higher, and ties keep registry order.
- Up and Down move the selection, wrapping. Moving the mouse over a row selects it.
- Enter or a click runs the command. Esc or a click outside closes the palette.
- While it is open, global shortcuts are off.

### 4.21 Find and replace bar

Added 2026-11-12.

**Visual.**
- A 36px bar between the banner slot and the code view: bg.panel with a 1px bottom hairline. It is 72px with the replace row.
- First row, at 8px padding and 4px gaps:
  - a 22px chevron button that toggles the replace row;
  - a 240px single-line field with the hint `Find`;
  - the option toggles `Aa` (match case) and `W` (whole word), 26x22 and radius 6. When on, they have a bg.pill fill with a mint border at 45%.
  - the count in 12px: `3 of 12`, `12 matches`, `1 match`, or `No results` in error colour. More than 10,000 matches read `10000+`.
  - right-aligned: previous, next and close buttons, 22px ghost buttons with painted glyphs.
- Replace row: a 240px field with the hint `Replace`, aligned under the find field, then outlined pills `Replace` and `Replace all`.
- In the code view, every match has a 1px amber outline (warn at 60%, radius 2). The current match is the selection.

**Behaviour.**
- **Opening:** Ctrl+F opens the bar and Ctrl+H opens it with the replace row. A single-line selection becomes the query.
- **Searching:** the query is literal text; regex is not supported yet. There is one query for all tabs, matched in the active buffer. Typing goes to the first match at or after the selection.
- **Moving between matches:** Enter goes to the next match and Shift+Enter to the previous, wrapping. F3 and Shift+F3 do the same from anywhere; with no query, F3 opens the bar.
- **Options:** Alt+C toggles match case and Alt+W toggles whole word, while the bar has focus.
- **Replacing:**
  - Enter in the replacement, or `Replace`, replaces the selected match and goes to the next one.
  - Ctrl+Alt+Enter, or `Replace all`, replaces every match as one undo step and shows `Replaced {n} matches`.
  - Replacing marks the buffer dirty.
- **Closing:** Esc, or the × button, closes the bar, clears the outlines and returns focus to the code.

**M2b: regular expressions.**
- A third toggle, `.*`, after `W`. Alt+E toggles it while the bar has focus. (Not Alt+R: that is the banner's `Reload and discard`.)
- The syntax is the `regex` crate's. A match never spans a line break.
- An invalid pattern turns the count into `Invalid regex` in error colour, with no outlines. The parser's message is the count's tooltip.
- In the replacement, `$1` and `${name}` insert capture groups; `$$` inserts `$`.

### 4.22 Settings, keymap, workspace trust and sessions

Added 2026-11-12 (roadmap M3, ADR 0007). Settings are TOML files. Since 2026-11-15 the Settings window (§4.36, ADR 0023) writes them too; the files can still be opened in the editor.

**Files.**
- `Open settings file` and `Open keyboard shortcuts` open `settings.toml` and `keymap.toml` in the config folder. `Open folder settings` opens the folder's `.atomacode/settings.toml`. A missing file is created from a commented template first. (`Open settings`, Ctrl+,, opened the file until 2026-11-15; it now opens the window.)
- Saving any of them applies it at once; so does an edit made outside AtomaCode.

**Problems.** A mistake in one of these files adds a row to the AtomaCode Output channel (§4.13) and the log file: `{file}:{line}: {message}`. A new error also shows the status `{file} has a problem. See Output › AtomaCode.` in error colour.
- Errors (bad TOML, an unknown key, a wrong type, an unknown command or key name) use the error row. Warnings (a section ignored until the folder is trusted) use the warning row.
- `{file}` is relative to the open folder or the config folder. The location is a link that opens the file at that line, like a rustudio error, and F8 reaches it.
- A file with an error is ignored as a whole; a bad `[[bind]]` entry is skipped on its own. A reload with the same problems adds no rows.

**Keymap.**
- The §7 shortcuts are the defaults. `keymap.toml` entries come first; `command = "-id"` removes a default.
- A chord's first step shows the status `{keys} pressed. Waiting for the next key.` If the second key matches no chord, it is swallowed and the status reads `{keys} then that key is not a shortcut` in error colour.
- The palette shows each command's effective shortcut: the user's binding if there is one.

**Trust.** `Trust this folder` adds the folder to the trust list. Status: `Trusted {folder}: git and its language servers are on, and its [lsp], [agents], [terminal] and font settings apply.` Git and the waiting language servers start at once, without reopening the folder.

**Restricted (ADR 0007, amended 2026-11-15).** While the open folder isn't trusted, AtomaCode runs no git in it (a repository's own config names programs git runs), agent checkpoints and worktree threads are off, the known language servers that can run the folder's code wait (§4.28), and the folder's own `[editor] font` and `[window] font` are ignored:
- **Status bar:** a `Restricted` chip right after the folder chip, warn wash, warn line and warn text with a warn dot. Tooltip: what is off until trust, then `Click to decide.` A click opens the trust question. It is there for as long as the folder isn't trusted.
- **Source control (§4.31):** the empty state with the micro label `RESTRICTED`, `Git is off until you trust this folder.`, `A repository's own settings can name programs git runs, so AtomaCode runs no git in a folder you haven't trusted.`, and the outlined pill `TRUST THIS FOLDER`, which opens the trust question.
- **Git commands** (stage or discard hunk, the conflict commands, blame, diff against HEAD, switch branch, fetch, pull, push) open the trust question instead.
- **Agent window (§4.26):** under the thread header, a 30px strip: the micro label `RESTRICTED` in warn, then `No checkpoints or worktree threads until you trust this folder.` in muted small text. `New thread in a worktree` is disabled, with the tooltip `Off until you trust this folder: worktrees run git, and git runs programs the repository names.` `Delete thread…` on a thread with a worktree or checkpoints shows no delete confirmation: the status `Trust this folder to delete the thread: removing its worktree and checkpoints runs git.` and the trust question in the main window, which comes forward. The thread stays. A thread with neither is deleted as anywhere else.

**The trust question (owner request, 2026-11-15).** A sheet in the unsaved-changes sheet's frame (§4.19):
- **When:** as a folder opens that the user was never asked about; whenever something that runs the folder's programs is tried while it is untrusted (a task, Run, Build, a test, the debugger, a git command); and from the `Restricted` chip and Source control's `TRUST THIS FOLDER`. It replaces the status messages that only said how to trust.
- **Label** `TRUST` in warn. **Title** `Do you trust {folder}?` **Body** `Until you trust a folder, AtomaCode runs none of its programs: no tasks, Run, Build, tests or debugger; no git, since a repository's own settings can name programs git runs; no agent checkpoints or worktree threads; no language server that can run the folder's code, such as rust-analyzer, gopls or clangd; none of the language servers, formatter, agents, shell or fonts its own settings file names. Trust it only if you know where it came from. You can read and edit its files either way.`
- **Buttons:** `NOT NOW` (ghost), then `TRUST THIS FOLDER` (primary).
- **Keys:** Esc and a click outside are `Not now`. **Enter does not answer:** trust is not given by a stray key. Tab reaches the buttons.
- **Trust:** as the command, with its status. What was tried is not started again; the user tries again.
- **Not now:** remembered for the folder, so opening it again doesn't ask. Status: `{folder} is not trusted: its programs and git don't run. Click Restricted in the status bar to trust it.`

**Sessions and hot exit.**
- Opening a folder brings back its tabs, carets, scroll, panels and the side tab. Starting without a folder argument reopens the folder open at the last quit, if it still exists.
- With hot exit on, quitting never asks. A tab that had unsaved edits comes back dirty with exactly that text. If its file changed meanwhile it shows CHANGED ON DISK; if the file is gone, DELETED ON DISK.
- **One window per folder keeps the session** (amended 2026-11-16, ADR 0007 decision 4): opening a folder takes its lock, `sessions/<hash>.lock`. A window that finds the lock held by another AtomaCode still opens the folder, but its tabs come back from disk without unsaved text, it writes no session and no last-folder pointer, and it quits as with hot exit off (the quit sheet, §4.19). Once, as the folder opens: an Output warn row and the status `{folder} is open in another AtomaCode window, so this one won't keep unsaved edits for next time.` (info). It doesn't take the lock when the other window closes; opening the folder again does. If the lock can't be made, Output says `Couldn't lock the folder's session ({error}). Two AtomaCode windows on one folder could write over each other's unsaved edits.` once, and the window behaves as without a lock.

**Auto-save** (`editor.auto_save`): `after_delay` saves a dirty buffer once it has not been edited for `auto_save_delay_ms`. `focus_change` saves dirty buffers when the editor loses keyboard focus, the active tab changes, or the window loses focus. Neither saves a buffer with a disk conflict or a failed save. A failure shows the usual NOT SAVED banner and status.

### 4.23 Search view (M2b)

Project search in the side panel (§2, Layout v2). Ctrl+Shift+F shows the view and focuses the query. A single-line selection in the editor becomes the query.

**Visual**, top to bottom, with 8px side padding:
- **Query row:** a chevron toggle for the replace row (as in §4.21), then a single-line field with the hint `Search`, full width.
- **Options row:** the `Aa`, `W` and `.*` toggles (§4.21 style), then on the right a 22px ghost `…` button that shows the glob rows.
- **Replace row** (when open): a field with the hint `Replace`, then a ghost button `Replace all`.
- **Glob rows** (when shown): `files to include` and `files to exclude` fields, comma-separated globs such as `src/**/*.luau`.
- **Summary row**, 12px text.muted:
  - while searching: `Searching… {n} results` (the 14px loading orb is not drawn yet, KNOWN_ISSUES);
  - done: `{n} results in {f} files`;
  - nothing found: `No results`;
  - over the cap: `Showing the first 10,000 results`.
- **Results tree**, using the §4.7 tree rows:
  - **File row:** chevron, file glyph, the file name in text.primary, then the folder path relative to the root in 11.5px text.muted. On the right, a count pill (11px, bg.raised, radius 8). Expanded by default.
  - **Match row:** indented one level. The line number in 12px mono text.gutter, then the line text in 12px mono text.code. The match has a mint-wash fill (`#213229`, the selection colour) and text.primary. A long line is cut to keep 12 characters before the match, with a leading `…`, so the match shows at the default panel width; without a cut, the indentation is trimmed.

**Behaviour.**
- **Searching:**
  - The search runs as you type, 150 ms after the last keystroke, on a background thread. Results stream in, and a new query cancels the running one.
  - It searches the open folder. It skips what `.gitignore`, `.ignore` and `.git/info/exclude` exclude, the `.git` folder itself, what `[files] exclude` leaves out (since 2026-11-16), and binary files (a NUL byte in the first 8 KiB).
  - A buffer with unsaved edits is searched from its text, not from disk.
  - Results are sorted by path, and stop at 10,000.
- **Opening:** a click or Enter on a match row opens the file, selects the match, scrolls it into view and focuses the editor. There is no band. Down from the query field moves into the results; Up and Down move between rows; Left, Right and Space collapse and expand files (§7 tree keys). Enter in the query searches at once.
- **Replacing:**
  - `Replace all` first shows the unsaved-changes sheet's frame with `Replace {n} matches in {f} files?` and `Cancel` / `Replace all`.
  - Open buffers are edited as one undo step each and stay dirty.
  - Files that are not open are written directly with the crash-safe save (§4.22). They have no undo, which the sheet says: `Files that aren't open are saved directly and can't be undone.`
  - Afterwards the status reads `Replaced {n} matches in {f} files`.
- **Refreshing:** results are not live. A watcher change to a file in the results adds a ghost `Search again` button to the summary row.

**Performance targets** (roadmap M2b): the first result within 200 ms on a 10,000-file folder, and no frame over 16 ms while results stream.

### 4.24 Go to file (M2b)

Ctrl+P. It reuses the palette (§4.20): the same modal, sizes and keys.
- Hint: `Go to file`.
- **Each row:** the file glyph, the file name with its matched characters in semibold, then the folder path relative to the root in 12px text.muted.
- **Matching:** the palette's fuzzy match against the path relative to the root. Matches in the file name rank above matches in the folders.
- **With an empty query:** the files opened most recently in this folder, newest first (kept in the session), then nothing else.
- **A `:line` suffix:** `init.luau:12` opens the file at line 12 as a jump (§5).
- **The file list** comes from the same ignore-aware walk as Search (with `[files] exclude` left out), made when the folder opens and kept current from watcher events. While the walk runs, the first row reads `Indexing… {n} files` in text.muted (the orb is not drawn yet, KNOWN_ISSUES).
- **Changes on disk** (user study item B5, 2026-11-16): the watcher's thread sorts each changed path by the ignore rules (the folder's own and those of the folders above it, as the walk reads them) and `[files]`; the UI thread takes at most 1,000 changes a frame, so a burst of thousands never stalls a frame. A new file goes in, a removed file or folder comes out, without a walk; a changed ignore file or a folder moved in walks again.
- **Performance target** (roadmap M2b): under 8 ms per keystroke on 50,000 paths.

### 4.25 Go to line (M2b)

Ctrl+G, with a file active. The palette modal with one field and no rows.
- Hint: `Line number, 1 to {m}`. `{line}:{col}` is also accepted.
- Enter jumps as §5 does: a static band, and the past-the-end status if needed.
- Esc closes. Text that is not a number shows the row `Type a line number between 1 and {m}` in text.muted.

### 4.26 Agent panel (M5)

**Status:** with ADR 0010 (architecture) and ADR 0011 (agent policy), both accepted 2026-11-13. Built in M5b, and the Changes card in M5c. It filled the right dock reserved by ADR 0008 until 2026-11-15. Since then (ADR 0022) it is the middle column of the agent window, §4.35: this section still describes that column, piece by piece.

**Container.**
- The conversation column of the agent window (§4.35), fill bg.panel.
- From top to bottom: the header, the worktree strip when the thread has a worktree, the transcript, then the composer.

**Worktree strip** (30px, 12px side padding; ADR 0016, amended 2026-11-16).
- The micro label `WORKTREE` in text.muted (tooltip: the worktree's path), and at the right the ghost pills `APPLY TO FOLDER` and `REMOVE`, both disabled while a turn runs.
- **Apply to folder** brings what changed in the worktree since the last Apply (or since it was made) into the folder, all or nothing. Status: `Applied {n} files from the worktree`; `Nothing new to apply since the last Apply`; `The worktree has no changes to apply`; the conflict, `The worktree's changes don't apply to the folder: {error}. Nothing changed.`; `The worktree is gone: its folder was deleted. Remove forgets it.`
- **Remove** asks first (§4.35 Confirmations). A worktree whose folder is gone is forgotten without asking: `The worktree's folder was already gone; the thread forgets it`. Done: `Removed the worktree`, and a new thread starts in the folder.
- In a folder that isn't trusted, both say `Trust this folder to apply the worktree: it runs git.` (or `remove`) and ask the trust question.

**Header** (36px; 12px side padding, 8px gaps).
- **The agent chip:** 24px tall, radius 12, bg.raised, 1px line.strong.
  - Contents: a 6px status dot, the agent name in 12px text.primary, then a down chevron.
  - Dot colours: mint when running; text.muted when not started; warn when not logged in; error when not installed, when it failed to start, or when it exited.
  - A click opens a menu of the agents (presets, then custom ones), each with its state: `Ready`, `Not installed`, `Needs Node.js` or `Can't start`. Picking one starts a new thread with it.
    - "Not logged in" is known only once the agent was used, so the menu doesn't show it; the chip's dot does.
  - The chip's tooltip shows the program path and the agent's own `agentInfo` name and version once known (ADR 0011 decision 1).
- **The thread title:** 13px text.secondary, cut with `…`. A new thread reads `New thread`.
- The History and New thread icon buttons that stood on the right are gone: the Tasks column (§4.35) lists the threads and has `New task`.

**Transcript.**
- A vertical scroll area with 12px side padding and 12px between items. It sticks to the bottom while it is at the bottom, as Output does (§4.13). Only visible items are laid out, as in `markdown.rs`.
- **User message:** a bg.raised block, radius 10, padding 8×10, 13px text.primary. Any attached selection shows under it as a chip, 11.5px text.muted, for example `Main.server.luau 12–18`.
- **Agent message:** Markdown (`markdown.rs`), 13px text.code, with no block around it.
- **Thought:** one collapsed row: a chevron, then the micro label `THOUGHT`.
  - While it streams, the 14px orb and `Thinking…` (12px text.secondary).
  - Expanded: 12.5px text.muted.
- **Tool call card:** bg.surface, 1px line.hairline, radius 8.
  - The header row is 28px:
    - a status glyph: pending is a hollow 7px ring in text.muted; in progress is the 14px orb; completed is the mint check; failed is a filled error circle;
    - the title, 12.5px text.primary, cut with `…`;
    - on the right, the first location as `{file}:{line}` in link colour, which jumps there (§5).
  - A click on the header expands the card:
    - text content shows in 12px mono text.code, up to 12 lines, then a ghost `Show all`;
    - diff content shows its path relative to the folder, then a unified diff (below), also cut at 12 lines;
    - terminal content shows `Terminal output isn't shown yet.` until M8.
- **Plan:** one row per entry, 12.5px. Pending is an outline box in text.muted, in progress a mint ring, completed the mint check with the text in text.muted.
- **Permission card:** bg.surface, 1px warn.line, radius 10, padding 10.
  - The micro label `PERMISSION` in warn, then the tool call's title in 13px text.primary. If the tool call carries a diff, it shows the first 12 lines of it.
  - Then the agent's options, in its order, as inline pills. The first `allow_once` option is the primary pill; the other allow options are outlined; reject options are danger outlined.
  - Once answered, the card shrinks to one line in text.muted: `Allowed once`, `Always allowed`, `Rejected`, `Always rejected` or `Cancelled`, then ` · ` and the title.
  - A request still open when the agent stops is recorded as `Cancelled`. A past thread's open request reads `The agent stopped before this was answered.`, with no buttons.
- **Turn end:** nothing for `end_turn`. Otherwise, one row in text.muted:
  - `Stopped` for `cancelled`;
  - `Stopped: the token limit was reached` for `max_tokens`;
  - `Stopped: the request limit was reached` for `max_turn_requests`;
  - `The agent refused this request` for `refusal`.
- **Error row:** error.wash fill, the error glyph, and the message in error colour (§4.14 style, 13px, wrapping).

**Changes card** (ADR 0010 decision 8). It ends any turn that changed files.
- bg.surface, 1px line.hairline, radius 8. Micro label `CHANGES · {n} FILES`; on its right, the ghost `Restore all` while one of this thread's own files, or an unclaimed one, is left (below).
- **Only this thread's changes** (ADR 0016, amended 2026-11-16, and its B6 follow-up). The turn's checkpoints hold every writer's changes, so each file is sorted:
  - **The thread's own:** AtomaCode wrote it for this thread, or this thread's tool calls name it (a diff, or the location of an edit, delete or move), no other thread and no write of the user's in AtomaCode (a save, Replace all, the Files tree, Save as) touched it during the turn or within 10 s after it, and the file still holds this thread's last text where that is known whole (AtomaCode's write, or a reported diff of the whole file). Listed first.
  - **Left out:** only another thread, or the user through AtomaCode, touched it.
  - **Not attributed:** anything else the checkpoints show (a command the agent ran, another program, or this thread and someone else both). Listed after the thread's own files, under the micro label `CHANGED DURING THIS TURN, NOT ATTRIBUTED`, whose tooltip says why. These rows have no `Reject hunk`, and `Reject file` asks with its own words (below). A not-attributed row no one else is known to have touched is *unclaimed*: `Restore all` puts it back only when the user ticks it on its sheet. The others (*shared*) `Restore all` always leaves.
- **One row per file:**
  - a chevron, the file glyph and the file name in text.primary;
  - the folder in text.muted;
  - `+{a}` in mint and `−{d}` in error, 12px.
  - Right-aligned: a ghost `Open` and a danger outlined `Reject file`.
- **Expanded:** a unified diff in 12px mono with 18px rows.
  - Hunk headers like `@@ -12,4 +12,6 @@` in text.muted.
  - Added lines on mint.wash, removed lines on error.wash, both in text.code. Context lines in text.secondary.
  - The diff shows up to 400 lines per file, then the row `{n} more lines. Open the file to see them.`
- **`Reject file`:**
  - It asks first, with the unsaved-changes sheet's frame and the micro label `REJECT`:
    - `Reject the agent's changes to {name}?`, `It goes back to how it was before this turn.`;
    - for a created file, `Delete {name}?`, `The agent created it in this turn.`;
    - for a not-attributed file, `Put {name} back to before this turn?`, `It changed during this turn, but AtomaCode can't tell that this thread changed it, or only this thread: a command it ran, another program, another thread or you may have. Every change made to it during the turn goes.`;
    - for a not-attributed file the turn's checkpoints show as new, `Move {name} to the Recycle Bin?` (Trash elsewhere), `It appeared during this turn, but AtomaCode can't tell that this thread created it: a command it ran, another program, another thread or you may have. It goes to the Recycle Bin, where you can restore it.`, with `Cancel` / `Move to Recycle Bin`;
    - `Cancel` / `Reject`. Enter rejects and Esc cancels.
  - **The file must still hold the agent's text** (the open buffer's, else the disk's). That is checked at the click and again at the confirm.
    - If it changed since, the button turns off with the tooltip `Changed since the agent wrote it`.
    - A failed check at the confirm shows the status `{name} changed since the agent wrote it. Nothing was rejected.`
  - **An open file** gets its old text as one undo step, and is saved. A file that isn't open is written with the crash-safe save. A created file is deleted when it is the thread's own, else moved to the Recycle Bin.
  - The status reads `Rejected the agent's changes to {name}` (`Put {name} back to before the turn` for a not-attributed file), `Deleted {name}` or `Moved {name} to the Recycle Bin`. The row shows `Rejected` in text.muted, which the thread keeps.
- **`Restore all`** (ADR 0016) does `Reject file` for each of this thread's own files left, after one sheet: `Restore this thread's {n} files to before this turn?`, `Files changed since the turn, and files not attributed to this thread, are left as they are. The conversation stays.`, `Cancel` / `Restore`.
  - **Unclaimed files** (B6 follow-up): when any are left, the sheet adds an unticked checkbox `Also put back {n} files not attributed to this thread:`, their names in text.code (six, then `and {n} more`), and in 12px text.muted `No other thread and no edit of yours in AtomaCode touched them during the turn: most likely a command this thread ran changed them, but another program may have. New ones go to the Recycle Bin.` Ticked, `Restore` puts them back too.
  - With none of the thread's own files left, the sheet asks about the unclaimed ones alone: `Put back {n} files not attributed to this thread?`, the same sentence, `Files changed since the turn are left as they are. The conversation stays.`, the names, and `Cancel` / `Put back`.
  - Enter doesn't confirm a sheet that would put unclaimed files back; a click on the button does.
  - The status says what it did and names what it left, and why: `Restored {n} files to before the turn. Left as they are: {names} (changed since the turn); {names} (not attributed to this thread)`. Up to three names per reason, then `and {n} more`. It is in error colour when anything was left.
- **When the agent wrote files itself,** the card ends with `Only changes the agent reported are listed.` in 12px text.muted.

**Composer** (bottom; 12px padding; a 1px line.hairline above).
- **The field:** multi-line, 3 lines tall, growing to 10 lines and then scrolling. 13px text.primary on bg.code, radius 10, 1px line.strong, and the mint focus ring.
  - Hint: `Ask {agent}…`. While a turn runs, the hint is `{agent} is working…` and Enter does nothing.
- **A 28px row under the field:**
  - **Selection chip:** shown while the editor has a non-empty selection, as `+ Selection · {file} {a}–{b}` (a ghost pill). A click attaches it, and it becomes the outlined pill `{file} {a}–{b}  ×`; a click on that removes it. The attached text is the selection at the moment of sending.
  - **Mode chip:** 22px, bg.raised, the mode's name in 12px, then a chevron. A click lists the session's modes.
    - The chip is in warn colour (text and a 1px warn.line border) when the mode is not the agent's ask mode (ADR 0011 decision 7).
    - The chip is hidden when the agent offers no modes.
  - **On the right:** the primary pill `Send`, disabled while the field is empty. While a turn runs it becomes the outlined `Stop`. After one `Stop`, it becomes the danger outlined `Stop agent`.

**States** (exact text).

| State | Exact UI text | Treatment |
|---|---|---|
| No folder open | `Open a folder to start a thread.` | 13px text.secondary, centred. Composer disabled. |
| Empty thread | `New thread with {agent}` · `{agent} uses your own {agent} settings, including its MCP servers and hooks.` | Centred: 13px text.primary, then 12px text.muted. |
| Not installed | `{agent} isn't installed` · `Install it, then send again:` · `{install command}` · `Copy` | Card with an error dot. The command is in 12px mono on bg.code. `Copy` is a ghost pill. Composer disabled. |
| Claude CLI missing | `The Claude CLI isn't installed` · `The Claude agent runs on your own claude CLI. Install it, then send again.` | As above (ADR 0011 decision 3). |
| Node.js missing | `{agent} needs Node.js. Install it from nodejs.org, then reopen AtomaCode.` | As above. |
| Starting (over 150 ms) | `Starting {agent}…` | 14px orb row. |
| Not logged in | `Not logged in to {agent}` · `Run this in a terminal, then send again:` · `{login command}` · `Copy` | Card with a warn.line border. The unsent prompt stays in the composer. |
| Failed to start | `Couldn't start {agent}: {error}` | Error row. |
| Agent exited | `{agent} stopped unexpectedly ({exit status}). See Output › {agent}.` · `Restart` | Error row with an outlined pill. `Restart` starts the agent again and re-attaches with `session/load` when it is offered. |
| Agent stopped by `Stop agent` | `{agent} was stopped.` · `Restart` | Row in text.muted with an outlined pill. |
| Past thread, agent without `loadSession` | `This thread can't be continued: {agent} can't reload past sessions.` | 12px text.muted above the disabled composer. |
| Past thread, not live | — | The composer is enabled. Sending starts the agent and re-attaches with `session/load`. |
| Path refused | Tool card status failed; Output row `Refused {path}: outside {folder}` in the agent's channel | Error answer to the agent (ADR 0010 decision 7). |

**Keyboard.**
- Ctrl+Alt+B shows the panel and focuses the composer. Pressed again, it hides the panel.
- In the composer: Enter sends, and Shift+Enter adds a line.
  - Esc stops a running turn. With no turn running, it returns focus to the editor.
- Tab moves through the cards' buttons. Enter or Space activates the focused one, as on the banner (§4.10).

**Repaints.**
- Events from the agent call `request_repaint`.
- While a turn runs, the orb animates at the §6 loading-orb rate, and only while an in-progress tool call or thought is visible.
- An idle thread requests no repaints.

**Performance target** (roadmap M5): 2,000 items draw in under 8 ms per frame. Only items inside the viewport are laid out and drawn; the others count with their last drawn height, or an estimate before that.

### 4.27 Problems tab (M6)

**Status:** with ADR 0012 (accepted 2026-11-13). It is the bottom panel's `PROBLEMS` tab (ADR 0008 decision 3), opened with Ctrl+Shift+M.

**Header.**
- Right-aligned: counts in the §4.13 format, `{w} warning(s) · {e} error(s)`, for every file in the folder.
- The `PROBLEMS` tab label carries the error count in error colour when it is above zero, 6px after the label, for example `PROBLEMS 3`. The label shows on the Output tab too.

**Body:** a tree with the §4.7 row metrics.
- **File row:** a chevron, the file glyph, the file name in text.primary, its folder relative to the root in 11.5px text.muted, and on the right a count pill (11px, bg.raised, radius 8). Expanded by default.
- **Problem row:** indented one level.
  - The level glyph (§4.14): error, warning, or for information and hints a 6px hollow circle in text.muted.
  - The message in 12.5px, in text.code for errors and warnings and text.secondary for the rest.
  - Then, in text.muted: the source and code (`luau`, `TypeError`), and `{line}:{col}`.
- **Order:** files by path, then problems by position.
- **Keys:** Up and Down move; Enter or a click jumps (§5 jump band); Left, Right and Space collapse and expand (§7).

**Empty states.**
- No language server for any open file: `No problems` (13px text.primary) and `Problems from language servers show here.` (12px text.muted).
- A server running with nothing reported: `No problems` only.

**F8 / Shift+F8** step through Problems in this order while the tab is shown, and through Output otherwise (ADR 0012 decision 6).

### 4.28 Code intelligence (M6)

**Status:** with ADR 0012 (accepted 2026-11-13). Everything here appears only for a file whose language has a running server, except a keyword's note and word completion below. All of it is built (M6a to M6c); where it differs is in `docs/KNOWN_ISSUES.md`.

**Squiggles.** A wavy 1.2px underline under the range: 2px amplitude, 4px period, at the text's baseline + 2.
- Colours: error, warn, and text.muted for information and hints.
- An empty range underlines the character after it, or the line's end.
- Drawn after the text, inside the code view's clip, through the decorations seam (ADR 0012 decision 6).

**Hover card.**
- Shown after the mouse rests 500 ms over code, or on Ctrl+K Ctrl+I at the caret. It closes when the mouse leaves both the word and the card, or on Esc.
- bg.surface, 1px line.strong, radius 8, padding 10, the tooltip shadow. At most 480px wide and 320px tall, scrolling inside.
- Below the word, or above when there is no room.
- The content is Markdown (`markdown.rs`). Diagnostics at that position come first, one per line, with their level glyph.
- **A keyword's note (owner, 2026-11-15).** When the file has no language server, or the server has nothing on the word, and the word is a keyword of the file's language, the card shows AtomaCode's own note (`keywords.rs`):
  - first line: the word as inline code, ` · `, then `{Language} keyword` (for shell: `shell keyword or built-in command`);
  - then a blank line and the note, one or two sentences with inline code for examples.
  - No card for the same word inside a string or a comment, and none for a name that is not a keyword.

**Completion popup.**
- 360px wide, at most 10 rows of 22px, below the caret (above when there is no room). bg.surface, 1px line.strong, radius 8.
- **Row:**
  - a 14px kind icon (§3.7): function and method (brackets around a dot) in syn.function; field, variable and property (a tag) in text.secondary; class and module (layers) in glyph.module; keyword (a key) in syn.keyword; a snippet (a cut sheet) and anything else (three lines) in text.secondary;
  - the label in 13px mono, with the typed characters in semibold text.primary;
  - `labelDetails` or `detail` right-aligned, in 12px text.muted, cut with `…`.
- The selected row has a bg.pill fill. Its documentation shows to the right in a hover-card frame (Markdown), when there is room.
- **Opening:** a server trigger character; one typed word character; or Ctrl+Space. Without a server, see word completion below.
- **Filtering:** as you type, with the palette's fuzzy match (§4.20) on `filterText` or the label.
- **Keys:** Up and Down move. Enter or Tab inserts. Esc closes. Typing a character that isn't a word character closes it, unless it is a trigger character.
- **Inserting:**
  - the item's `textEdit`, or its `insertText`, or its label, plus `additionalTextEdits`, all as one undo step;
  - a snippet goes in with its placeholders' text (ADR 0012 decision 7, as amended).
- **Snippet stops (M16a).** A snippet's `$1`, `${2:name}` and so on are its stops.
  - The first stop is selected when the snippet lands, so typing replaces its placeholder.
  - Tab selects the next stop and Shift+Tab the one before. The last is `$0`, or the end of the snippet; reaching it ends the snippet, and Tab is a plain Tab again.
  - A number used more than once is one stop with a caret at each place, and a bare `$1` shows the text of its `${1:name}`.
  - Esc ends the snippet and keeps the focus. So does moving the caret out of the snippet's text.
  - With the completion list open, Tab still accepts its selected item.
  - A snippet with no numbered stop has nothing to step through: the caret goes to `$0`, or to the end.
- **Word completion (2026-11-19, user study item edit-05).** For a file no running server completes (none installed, waiting for trust, starting, crashed, or one without `completionProvider`), the same popup lists words instead of a server's items. `[editor] word_completion` (default `true`; Settings › Editor › Complete words) turns it off; the list is then the extension snippets alone, as before.
  - **Items:** the file's words of 3 or more chars, nearest the caret first; then the words of the other open files of the same language (`keywords.rs`'s language, or the same ending for a file it doesn't know); then the language's keywords (`keywords::of_file`); then its common built-in names (`keywords::builtins_of_file`: Python, Luau, JavaScript and TypeScript; amended 2026-11-19); then the extension snippets. A word that is also a keyword or a built-in is one row, with that icon. Never the occurrence the caret is in (the same word elsewhere is a row), never a word that starts with a digit. Words are `intel.rs`'s word chars (letters and digits of any script, and `_`).
  - **Icons:** a word has the plain-text icon (three lines) in text.secondary, a keyword the key in syn.keyword; a built-in name the function, class or variable icon, as a server's item of that kind.
  - **Order:** a snippet named as the typed text, then the word equal to the typed text, then the words that start with the typed text in its case, then in any case, then the other fuzzy matches (§4.20); within each, the better fuzzy score, then nearness (this file by distance from the caret, then other files, then keywords, then built-in names, then snippets). At most 50 rows.
  - **A whole word typed (amended 2026-11-19, review of edit-05):** a list that opens by itself shows only when a row offers more than the typed text (a snippet of that name, or a longer word that starts with it), and closes when none is left as you type; fuzzy rows show after such a row, or on Ctrl+Space. When the selected row is the word already typed, Enter isn't taken: it starts a new line, which closes the list. Tab still takes the row.
  - **Opening:** by itself when the word being typed reaches its third char (a list of snippets alone, opened on the first char, takes the words in then), not when that word starts in a string or a comment (`CodeView::tok_at`); Ctrl+Space anywhere. Keys, filtering and inserting as above.
  - **Reading the words:** when the list opens, at most 20,000 lines and 1 MB of the file around the caret, and up to 5,000 distinct words in all. Another open file is read again only when it changed (its document and revision); one over 1 MB is skipped, and only its first 20,000 lines are read. Lines over the code view's `LONG_LINE` (10,000 chars) are skipped. Nothing is read on the other keystrokes.
  - A server that starts later replaces the list at the next word char, and is asked from then on.

**Signature help.**
- A 1-line card above the caret, in the hover card's frame: `name(a: number, b: string): number`.
- The active parameter is in semibold text.primary, the rest in text.secondary. With several signatures, `1/3` shows in text.muted, and Alt+Up / Alt+Down switch.
- It opens on the server's trigger characters, and closes on `)` past the call, on Esc, or when the caret leaves the call.

**Navigation.**
- **F12 and Ctrl+Click** go to the definition. Ctrl+hover underlines the word in link colour when the server offers definitions.
  - One result jumps (§5 band).
  - Several open the palette (§4.20) with `{file}:{line}` rows and the line text.
  - None: status `No definition found for {word}`.
- **Shift+F12** shows references in the Search view (§4.23), with the summary `{n} references to {word}`. A new search query replaces them.
- **Ctrl+Shift+O and Ctrl+T** are palette modes:
  - hint `Go to symbol in file` or `Go to symbol in folder`;
  - rows: a kind glyph, the name, and the container or file in text.muted;
  - fuzzy filtered; for the folder, the server is asked again as you type, 150 ms after the last key.
- **Go back and Go forward (2026-11-19, user study item edit-02).** Alt+Left and Alt+Right (Ctrl+- and Ctrl+Shift+- on macOS), the mouse's back and forward buttons anywhere in the window, and the top of the Go menu. Each of these jumps first leaves the place the caret was at, as a file and a char:
  - every jump of §5 (F12, Ctrl+Click, Problems and Output rows, F8, a terminal link, a reference or search result), Go to line, Go to symbol, Go to file and opening a file from the Files tree;
  - a tab picked by a click or by a Ctrl+Tab run (one place, where the run started);
  - a click or Ctrl+Home / Ctrl+End that moves the caret more than 10 lines. Arrow keys, PageUp and PageDown, Shift+Ctrl+Home / End and typing leave none.
  - A jump to the line the caret is on leaves none; two places in a row on one line are one, the newer. At most 50 are kept, the oldest going first. A new place after Go back drops the Forward ones.
  - A place follows edits while its tab is open (through the document's journal; past it, its line and column, clamped). A closed tab's file opens again at the place's line; a deleted file's places are skipped without a word, and one that no longer opens as text with the status `Skipped a place in {name}. {why}`.
  - Go back with the completion list, signature help, the rename field or the code-action menu open only closes it. The caret goes to the place without the jump band, and the line is centred when it is off screen.
  - Per window, kept in the folder's session. The debugger's stops and the agent window's Code column leave no place.

**Rename (F2).**
- A field over the word, 24px tall: bg.code with a 1px mint border, holding the word selected.
- Enter applies and Esc cancels.
- **The edit:** with more than one file, the Replace-all sheet frame confirms: `Rename {old} to {new} in {f} files?` · `Files that aren't open are saved directly and can't be undone.` A rename inside one open file applies with no sheet.
- Status: `Renamed {old} to {new} in {f} files`.

**Code actions (Ctrl+.).**
- A menu at the caret in the completion popup's frame, listing the actions' titles; preferred ones come first, with a mint dot.
- A light-bulb glyph (a 6px warn dot) in the gutter on the caret line shows that a quick fix or a preferred action exists. It is asked for 300 ms after the caret stops. Other actions (luau-lsp's Sort and Extract, offered on every line) show only in the Ctrl+. menu.
- An action that comes without its edit is resolved (`codeAction/resolve`) when picked.
- **Format document (Shift+Alt+F)** runs StyLua (ADR 0012 decision 10), an extension's formatter, or else the file's language server (ADR 0021 decision 3); its states are in the table below.
- **Format on save (2026-11-21, user study item lang-05).** With `[format] on_save`, Ctrl+S formats the same way first. Through the language server the save waits for the answer, with no indicator, and saves once its edits are in. After 1.5 s without one it saves what is on screen and the status says `Saved without formatting: {label} didn't answer in time.` (information, 3 s). A save that fails shows its own error instead; one whose disk check couldn't read the file shows that note, then `Not formatted: {label} didn't answer in time.` (amended 2026-11-21, in review). Typing during the wait saves at once, unformatted, with no status of its own. Auto-save and Save all never format.

**Language server chip** (status bar, after the link chip).
- 18px, bg.raised, 1px line.strong. The server's name (`Luau`) in 12px text.secondary.
- **While a `$/progress` runs:** the 14px orb and its title, for example `Luau: Indexing 120/400`.
- **Crashed beyond the restart limit:** error colours and `Luau stopped`. A click opens its Output channel.
- **Tooltip:** the server's path and its version from `initialize`, then `Click to show its Output.` or, for a stopped server, why it stopped when it said (the fix when one is known, else its own words; 2026-11-16) and `Click to restart it.`
- **The palette** also has `Restart language server` (every server) and `Show Problems`.

**A language server that is not installed (owner, 2026-11-15).** For the file on screen, when its known server's program is not on `PATH`, or (2026-11-20, user study item lang-10) is there in name only: it exited before it answered `initialize` after rustup's proxy said on stderr that its component is missing (`Unknown binary`, `is not installed for the toolchain` or `rustup component add`; rust-analyzer installed by rustup without `rustup component add rust-analyzer`). Such a server's stderr lines go to its Output channel at warn, with `{label} exited before it started ({exit status}): it is not installed. It said:`; no status, no restart. It counts as not installed until it answers `initialize`:
- **Its label (2026-11-16):** each known server has a `label` in `builtin/servers/package.json`, for people: `JavaScript and TypeScript` (typescript), `Python (pyright)`, `Rust (rust-analyzer)`, `Go (gopls)`, `C and C++ (clangd)`, `JSON`, `HTML`, `CSS`, `YAML`, `TOML (taplo)`, `Zig (zls)`, `Markdown (marksman)`, `Bash`. Its chip, Output channel, install sheet and the chips below use the label; `{name}` stays the `[lsp.<name>]` key. A server without a label is shown by its name.
- **Chip:** after the server chips, 18px, bg.raised, 1px line.strong, a warn dot, `{label} server not installed` in 12px text.secondary; hover fill bg.pill. Tooltip: `Tooltips for functions, completion and problems in this file come from this language server. Click to see how to install it.`
- **A click** opens a sheet in the unsaved-changes sheet's frame (§4.19). Label `LANGUAGE SERVER` in warn. Title `Install the {label} language server?`. The body starts with `The {label} language server, {command}, explains functions in this file when you hover them, completes names and reports problems.` Then one of:
  - the tool is on `PATH`: `AtomaCode types this into a terminal tab:` and the command on its own line. Buttons `CANCEL`, `RUN IN TERMINAL`;
  - the tool is missing (2026-11-20, user study item lang-28): where to get it, then `After that, Atoma Code types this into a terminal tab:` and the command. npm: `{short} runs on Node.js. Install Node.js (the LTS version) from https://nodejs.org, then click Look again.`; rustup or cargo: `{short} is installed with {tool}, which comes with Rust. Install Rust from https://rustup.rs, then click Look again.`; go: `{short} is installed with Go. Install Go from https://go.dev/dl, then click Look again.`; dotnet: `{short} is installed with the .NET SDK. Install it from https://dotnet.microsoft.com/download, then click Look again.`; any other: `{tool} is not on your PATH. Install it, then click Look again.` `{short}` is the label's part in brackets (`pyright`), else the program. Buttons from the right: `OPEN {HOST}` (primary; `OPEN NODEJS.ORG`, `OPEN RUSTUP.RS`, `OPEN GO.DEV`, `OPEN DOTNET.MICROSOFT.COM`; none for another tool), `LOOK AGAIN`, `CANCEL`;
    - pyright, with npm missing, adds `Or, without Node.js, with Python's pip (it fetches Node.js for pyright):`, `{python} -m pip install "pyright[nodejs]"`, then, with no Python found, `pip puts pyright-langserver in Python's Scripts folder, which must be on your PATH.` When a Python is found (not the Store's stand-in; `py` too), the last sentence is `Install with pip runs it in a terminal tab. Atoma Code then finds pyright-langserver in Python's Scripts folder, on your PATH or not.` and `INSTALL WITH PIP` sits after the page's button. It runs that line as Run in terminal does, and asks that Python on a thread for the folders pip puts programs in (`sysconfig`'s `scripts` path, its own and the user scheme's). While the install is watched, the first of those folders that holds the program goes on Atoma Code's `PATH`, and the status when it starts adds `Its folder, {folder}, is not on your PATH: add it there, or Atoma Code won't find it next time.` (amended 2026-11-20, from the review of lang-28);
  - no one-line install: the server's own sentence, with where to get it and `then click Look again`, in place of the whole body. Buttons `OPEN {HOST}` for the page it names, `LOOK AGAIN`, `CANCEL`.
  - Buttons that don't fit on one row wrap onto a second, from the right (any sheet). Enter runs `RUN IN TERMINAL`; it opens no page.
- **Open {host}** opens the page in the browser and leaves the sheet open. **Look again** reads `PATH` again on a thread (two `reg export` runs on Windows, the login shell elsewhere after a launch from the desktop) and leaves the sheet open; then the server found starts and the sheet closes (`{label} is installed: starting it.`), or the sheet, whose words and buttons are worked out when it opens and after each look (not each frame: each needs a few `PATH` scans), shows Run in terminal and the status says `Found {tool}: Run in terminal installs the {label} language server.`, or the status says `Looked again: {tool} is still not on your PATH.` (`{program}` for a server with no one-line install).
- **Run in terminal** shows the Terminal tab, types the command into a new terminal, and sets the status `Installing the {label} language server in the terminal. It starts by itself when that is done.` Every 3 seconds the program is looked for, with `PATH` read again first: each time on Windows, at most every 30 seconds elsewhere. After 20 minutes the watch stops; for a pip install the status then says `Stopped looking for {program}: it is not on your PATH or in {folders}. The terminal tab shows what pip said.` When it is found: `{label} is installed: starting it.`, and the chip becomes the server's own. `PATH` is also read again when the window gets the focus back, at most every 30 seconds, and a missing server found then starts with the same status.
- **A server there in name only (2026-11-20)** is started again at each of those looks (every 3 seconds while an install is watched, and when the window gets the focus back); a try that fails the same way adds one info row to its channel and nothing else. When it answers `initialize`, the status says `{label} is installed: starting it.`, the watch stops, the sheet closes if it is this server's, and the chip becomes the server's own.

**A language server that can't start (2026-11-16).** A known server that exits before it answers `initialize` and wrote something on stderr, or any server that answers `initialize` with an error, sets the error status `{label} couldn't start: {its last stderr line, or its error message}`, and the same row goes to its Output channel. A known exit with nothing on stderr sets no status. When the reason has a known fix, the status is the fix alone, `{fix}.`, with its command first so that a narrow window's cut still shows the command (the chip already names the server), and the channel's row is `{label} couldn't start. {fix}. It said: {reason}` (typescript-language-server's reason is 215 characters: with it, the fix would be cut off in the message slot). The one fix so far is typescript's, for typescript-language-server's `valid TypeScript installation` message: `Run npm install -g typescript@6: no usable TypeScript (TypeScript 7 has no tsserver yet)`, or, when the message says the workspace's TypeScript `provides no tsserver`, `Run npm install -g typescript@6: TypeScript 7 has no tsserver yet`. A server that refused `initialize` is stopped; its chip shows it stopped, and its tooltip keeps the fix (or the reason) after the status has gone, until it is restarted. A server stopped after three crashes adds `It said: {its last stderr line}` to `{label} language server stopped. See Output › {label}.`, and its chip's tooltip keeps that line.
- **The chip (2026-11-20, user study item lang-10):** a known server that exited before `initialize` for any other reason than not being installed (a bad config, say) is left off, with no restart and no server chip; for the file on screen, after the server chips, a chip `{label} couldn't start`: 18px, warn.wash fill, 1px warn.line, a warn dot, 12px warn text; hover fill bg.raised. Tooltip: `It exited before it started. It said: {its last stderr line}` (or `It exited before it started, and said nothing.`), then `Click to show its Output.` A click opens Output on its channel, where its last stderr lines (up to 10) are kept at warn after `{label} exited before it started ({exit status}): so it is left off. It said:`. It is tried again at the same looks as a server there in name only (above), and the chip goes once it answers `initialize`. A server turned off (`enabled = false`) has no chip of any kind.

**A language server that waits for trust (ADR 0007, amended 2026-11-15).** For the file on screen, when its known server is marked `runsProjectCode` (rust-analyzer, gopls, clangd, typescript, pyright, zls, bash), or a `[lsp.<name>]` of the user's own takes such a server's name or one of its file types, and the folder isn't trusted, the server is not started, and not looked for on `PATH`:
- **Chip:** in the `not installed` chip's place and style, `{label} server waits for trust`. Tooltip: `This language server can run the folder's own code (build scripts, its toolchain), so it starts once you trust the folder. Click to decide.` A click opens the trust question.
- **Trusted:** the chip goes and the server starts at the next frame, or shows `not installed`. Stop trusting stops it again.

**States** (exact text).

| State | Exact UI text | Treatment |
|---|---|---|
| File over the line limit | Status: `{file} is over {n} lines: language features are off for it.` | 4 s, once per file open |
| File with a lone CR | Status: `{file} has old Mac line endings (CR): language features are off for it.` | 4 s |
| Server not found | Output › {name}: `{command} was not found on PATH. Set [lsp.{name}] command, or install it.` | Chip in error colours: `{name} not found` |
| Server crashed, restarting | Output › {name}: `{name} language server exited ({status}). Restarting.` | Chip shows the orb while restarting |
| Server stopped after 3 crashes | Status: `{name} language server stopped. See Output › {name}.` | Chip `{name} stopped`; its tooltip offers `Restart language server` |
| No sourcemap (luau), rustudio or Rojo folder (`rustudio.toml`, a `*.project.json` or the sourcemap file at the root) | luau-lsp's own message as an error status and row, then Output › Luau: `No sourcemap.json: requires between scripts can't be resolved. rustudio writes sourcemap.json when [sourcemap] is on in rustudio.toml; with Rojo, run rojo sourcemap -o sourcemap.json.` | Warning row, once per folder; not when the sourcemap file exists (luau-lsp couldn't read it, and its own message says so) |
| No sourcemap (luau), any other folder | luau-lsp's own message as an Info row in Output › Luau | No status, no fix row (2026-11-16) |
| No Roblox definitions (luau) | Output › Luau: `No Roblox type definitions: game and workspace complete nothing. Click "Roblox types missing · Download" in the status bar, or run "Download Roblox type definitions" from the command palette.` | Info row, once per folder, when the built-in Luau first starts while either downloaded file (`globalTypes.None.d.luau`, `en-us.json`) is missing; the docs file counts only when `[lsp.luau] docs` and `--docs` aren't set. Not when `[lsp.luau] definitions` or a `--definitions` argument is set |
| No Roblox definitions, the chip (2026-11-16) | Chip after the Luau chip, for a file the built-in Luau serves: `Roblox types missing · Download`. Tooltip: `Without luau-lsp's Roblox type definitions, game, workspace and the Roblox classes complete nothing. Click to download them (about 8 MB). It needs curl, which Windows 10 1803+, macOS and most Linux have. Right-click if this isn't a Roblox project.` | The `not installed` chip's style (warn dot). Click runs the download. Right-click menu: `Not a Roblox project` hides it for the folder (kept in the session); the palette command `Download Roblox type definitions` shows it again |
| Downloading definitions | Status: `Downloading Roblox type definitions…`, then `Downloaded Roblox type definitions. Luau restarted.` The chip: `Downloading Roblox types…` with the dotted ring, not clickable | On success the chip goes. On failure: `Couldn't download {file}: {curl's message}` in error colour, and the chip stays in error colours as `Roblox types download failed · Retry`, the message first in its tooltip, until clicked again. Nothing retries by itself |
| StyLua missing | Status: `StyLua isn't installed. Install it, then try again.` | Error colour, 4 s |
| Formatting failed | Status: `StyLua couldn't format {file}: {first line of its stderr}` | Error colour, 4 s; the buffer is unchanged |
| No formatter and no server that formats | Status: `There is no formatter for {file}.` | Error colour, 4 s |
| Format on save, the server too slow (2026-11-21) | Status: `Saved without formatting: {label} didn't answer in time.` | Information, 3 s; saved as it is |

### 4.29 Editing (M7)

**Status:** built (M7a to M7c). Every operation here works at every caret, and each one is a single undo step. These are editor widget keys (§7), so `keymap.toml` can't rebind them.

**The indent unit.** A file indents with a tab, or with 2 or 4 spaces. The unit is read from how its first 2,000 lines step in. A file with no indentation yet gets a tab, StyLua's default. Tab inserts the unit.

**Enter** carries the line's indentation to the new line. What opens a block depends on the file's language (M16a):
- **Luau** (`.luau`, `.lua`): it adds one unit after a block opener. The line's last block keyword is `function`, `then`, `do`, `else` or `repeat`, with no `end` or `until` after it. Ending the line with `(`, `[` or `{` also counts. Comments and strings don't count.
- **Python** (`.py`, `.pyi`): one unit after a line that ends with `(`, `[`, `{` or `:`.
- **Every other file:** one unit after a line that ends with `(`, `[` or `{`. Luau's keywords mean nothing there.
- Between a bracket pair, such as `{|}`, the closer moves to a line of its own at the outer indentation, and the caret goes on an indented line between them.

**Dedent.** When a line comes to read only `}`, `)` or `]` as you type its last char, it steps out by one unit. In a Luau file `end`, `else` and `until` do the same. That happens only if the line is indented at least as deep as the line above.

**Pairs.**
- Typing `(`, `[`, `{`, `"`, `'` or `` ` `` adds the closer when the next char is a space, a closer, `,`, `;` or the line's end.
- With a selection, it wraps the selection instead.
- Quotes don't pair after a word char (`don't`) or inside a comment or string. A Luau line is read with the Luau lexer; in another language the code view's colours say what is a comment or a string.
- Typing a closer, or a quote, right before the same char steps over it.
- Backspace inside an empty pair removes both.

**Bracket match.** The bracket before the caret (else the one after) and its partner get a 1px text.muted outline, radius 2. The search reaches 50,000 chars. A bracket in a string or a comment pairs only with another one there, and a bracket in code only with one in code (M16a).

**Comments (Ctrl+/, Shift+Alt+A).** The syntax comes from the file type: a line token, a block pair, or both. An extension's language configuration gives it, else the built-in table (by file name, such as `Makefile` or `Dockerfile`, then by ending; `.S` takes `//`, `.s` takes `#`), and `[lsp.<name>] comment` sets the line token over both (ADR 0020, amended 2026-11-16).
- **Ctrl+/ with a line token:** every line the selections touch gets the token and a space at the shallowest indentation of those lines. Blank lines are skipped. When every non-blank line already starts with the token, it comes off instead, with one following space.
- **Ctrl+/ with a block pair only** (CSS, HTML, Markdown, `.ld`): each non-blank line is wrapped at its own indentation, `/* a */`, trailing spaces left after the closer. When every one is wrapped already, the markers come off with one space each. When only some are, the others are wrapped too.
- **Shift+Alt+A:** each selection is wrapped in the block pair and stays on its text; a selection that is a comment, or sits right inside one, is unwrapped. A caret gets `/*  */` with the caret inside, and inside an empty one it removes it.
- **Refused, with a status and no change:** text to wrap that already holds the opener or the closer (`/*`, `*/`, `<!--`, `-->`), as block comments don't nest; Shift+Alt+A in a language with line comments only. Text with another marker between its own, such as `/* a */ b /* c */`, is two comments, not one to unwrap, so it is refused too (2026-11-16).
- **No known syntax:** nothing changes, and the status bar says `AtomaCode doesn't know how a.xyz comments. Install its language extension.`
- Each is one undo step, on every caret, with CRLF kept.

**Line commands.**

| Keys | Action |
|---|---|
| Alt+Up / Alt+Down | Move the touched lines past the line above or below. The selections move with them. |
| Shift+Alt+Up / Shift+Alt+Down | Copy the touched lines above or below them. The selections stay on the upper copy, or go to the lower one. |
| Ctrl+Shift+K | Delete the touched lines. Each caret keeps its column on the line that comes up. |
| Ctrl+L, triple-click | Select the whole lines touched, line break included. Pressed again, one more line. |

**Multi-cursor (M7b).** The newest caret is the primary: the view follows it, and the popups (§4.28) open at it.

| Keys | Action |
|---|---|
| Alt+Click | Add a caret |
| Shift+Alt+drag | Select a column: one selection per line, between the drag's start and end x |
| Ctrl+Alt+Up / Ctrl+Alt+Down | Add a caret on the line above the first selection, or below the last. It takes the column of the caret the run started from. |
| Ctrl+D | A lone caret selects its word. After that, each press adds the next occurrence of the primary's text, wrapping round. |
| Ctrl+Shift+L | Select every occurrence of the primary's text, or of the word at a lone caret |
| Esc | With several selections, keep only the primary. With one, Esc leaves the editor as before. |

**Mouse.** Dragging past the top or bottom edge scrolls the view, and keeps scrolling while the mouse is held still. The pointer counts as at most 3 lines beyond the edge.

**IME.** The text being composed shows at the caret, underlined, over the code after it, until it is committed.

**Folding (M7c, ADR 0006 amendment).**
- **Ranges** come from the language server's folding ranges when it offers them. They are asked for once the text has rested 300 ms. Otherwise they come from indentation: a header line whose next non-blank line is deeper folds down to the last line deeper than it. The closing `end` stays visible.
- **Gutter:** a 12px chevron column between the numbers and the text, 1.2px text.gutter strokes. A folded header always shows `›`. Other headers show `⌄` while the mouse is over the gutter. A click on a chevron folds or opens.
- **The folded header** shows a `⋯` marker 6px after its text: 22 × 14px, bg.raised, radius 4, text.muted. A click opens it. The hidden lines' numbers are skipped.
- **Keys:** Ctrl+Shift+[ folds the innermost range around the caret, and Ctrl+Shift+] opens it. The palette has `Fold all` and `Unfold all`. A caret a fold hides goes to its header's end.
- **Up, Down, PageUp and PageDown** step over hidden lines.
- **A fold opens** when an edit touches its hidden lines, or when a caret, a jump, a find match or an agent's edit lands in them.
- **Across restarts (M16a):** the session keeps each tab's closed folds. They come back with the tab, unless the file changed on disk while AtomaCode was closed.

**Highlighting budget.** Lexing gets 4 ms per frame. Lines it hasn't reached yet show plain and colour in over the next frames, so a first jump deep into a large file doesn't stall a frame.

**Ctrl+Tab** steps through the tabs most recently used first, while Ctrl is held. The tab it lands on becomes the most recent when Ctrl is let go. Ctrl+Shift+Tab steps the other way. Ctrl+PageDown and Ctrl+PageUp keep the strip order.

**Status bar.** Left of `Ln {l}, Col {c}`, 12px apart in 12px text.secondary: the encoding (`UTF-8`, or `UTF-8 with BOM`), the line ending (`LF` or `CRLF`) and the indentation (`Tabs` or `Spaces: {n}`).

**Graphemes.** Left, Right, Backspace and Delete move by grapheme, so an emoji with a skin tone is one step. CRLF counts as one.

**Undo.** A run of single-char Backspaces joins one group, the same way typing does. So does a run of single-char Deletes (M16a); the two runs are separate groups. History keeps the last 10,000 groups, and at most about 64 MB of changed text; past either the oldest go first, but the newest group is always kept (ADR 0006, amended 2026-11-16).

### 4.30 Terminal (M8)

**Status:** built (M8a, M8b; ADR 0013).

**Links.** Ctrl+Click on `path`, `path:line` or `path:line:col` opens the file at that place, if it exists relative to where the terminal started (or as an absolute path). Wrapping quotes, brackets and trailing punctuation are ignored, and a Windows drive's colon is part of the path.

**Agents' commands** (ACP `terminal/*`) don't open a tab. Their output streams into the tool card (§4.26): the last 12 lines, or all with `Show all`, in 12px mono text.code. Below them, in text.muted: `Running…`, then `exited with code {n}` or `killed`.

**`Log in`.** When an agent isn't logged in (§4.26) and has a login command, an outlined `Log in` pill under the card opens a new terminal tab with that command typed and run.

**The tab.** `TERMINAL` is the bottom panel's third tab, after `OUTPUT` and `PROBLEMS`.
- **Header:** after the tab labels, one chip per terminal: `{n} {title}`, in 12px text.muted, or text.primary on bg.raised for the active one. A dead terminal adds ` · exited`.
- `+` starts a terminal and `×` kills the active one.
- **Title:** the shell's own title (OSC 0/2). A title that is the shell's `.exe` path shows as its name.
- Showing the tab with no terminal starts one in the open folder.

**The grid.** 13px mono on bg.code, 18px rows, 8px padding. The panel's size sets the columns and rows, and the shell is told on every change.
- **Colours:** the 16 ANSI colours tuned to the theme, the 256-colour cube and greys, true colour, and the shell's own palette changes (OSC 4).
- **Attributes:** inverse, dim, hidden, italic, underline and strikethrough.
- **Cursor:** the shell's shape in mint while focused; a hollow mint block otherwise.
- **Scrollback:** 10,000 lines, scrolled with the wheel. Typing jumps back to the bottom.
- **Selection:** drag selects; a double-click selects a word, in text.code's selection colour.
- **Repaints:** only when the shell writes something.

**Keys** while the terminal is focused:
- Everything goes to the shell (xterm sequences, with application-cursor mode honoured), Esc and Tab included.
- Ctrl+C copies when there is a selection, and otherwise sends an interrupt. Ctrl+V pastes, in bracketed-paste markers when the shell asks for them.
- AtomaCode's own shortcuts (§7) still win.

**Commands:** `Show terminal` (Ctrl+\`), `New terminal` (Ctrl+Shift+\`), `Kill terminal`.

**Shell:** `[terminal] shell` and `args` in settings, else pwsh, Windows PowerShell or cmd on Windows, and `$SHELL -l` or `/bin/sh` elsewhere (ADR 0013 decision 2).

**States.**

| State | Exact UI text | Treatment |
|---|---|---|
| Starting | `Starting a terminal…` | Centred, 13px text.secondary |
| No shell found | `No shell was found: pwsh, powershell and cmd are all missing from PATH.` | Centred; also a status in error colour |
| Start failed | `Couldn't start {shell}: {error}` | Same |
| Shell ended | Chip `{n} {title} · exited`; `{title} exited with code {n}` at the body's top right | 12px text.muted. The grid stays readable. |

### 4.31 Source control (M9)

**Status:** M9a built (ADR 0014). Hunks, branches, remotes, blame, diff and conflicts come in M9b. Resolving conflicts and the stopped-command banner added 2026-11-16 (ADR 0014, amended); unreadable folders, the diverged-pull question and full git errors the same day.

**The view** is the side panel's fourth: the branch glyph, `Source control (Ctrl+Shift+G)`.
- **Label row:** `SOURCE CONTROL · {branch}`.
- **Banner** (added 2026-11-16, ADR 0014 decision 3 amended), above the message box while a merge, rebase, cherry-pick or revert is stopped:
  - the title in semibold body size, warn colour: `Merging {other} into {branch}` (`{other}` is `main of origin` for a `git pull`'s merge), `Rebasing {branch} onto {onto} (step {n} of {m})` (`{onto}` a non-symbolic ref, such as `origin/main`, else the short hash; no step when git keeps none), `Cherry-picking {hash7}`, `Reverting {hash7}`;
  - a line in 12px text.muted: merge `Resolve the conflicts, then commit.` or `Commit to finish the merge.`; the others `Resolve the conflicts, then Continue.` or `Continue when you're ready.`;
  - inline pills: `Continue` (primary; not for a merge; disabled while a conflict is left or git works), `Skip` (ghost; rebase only), `Abort` (ghost). Abort and Skip ask first, in the confirmation sheet with the tag `GIT` and Enter not answering: `Abort the {merge|rebase|cherry-pick|revert}?` / `The branch and the files go back to how they were before it started. Your conflict fixes are lost.` / `Abort`; `Skip this commit?` / `The rebase goes on without it: its changes, and your fixes to its conflicts, are dropped.` / `Skip`.
- **Message box:** 3 rows, hint `Message (Ctrl+Enter commits)`. Below it, `Commit` (primary; disabled without a message or staged changes, except while merging with no conflict left) and `Amend` (ghost; needs a message). While git works, `Working…` in text.muted. While merging, an empty box takes `MERGE_MSG` without its `#` lines, once per merge; when the merge ends without that commit (Abort), the message is taken out again if it is unchanged.
- **Sections:** `CONFLICTS n`, `STAGED n`, `CHANGES n`, as micro labels. Each row is 22px:
  - the file name in its status colour, then its folder in 11.5px text.muted;
  - the status letter at the right, in semibold 11px;
  - on hover, a `+` (stage) or `−` (unstage) button. The section header has one for all its files.
  - A Conflicts row's `+` is `Mark resolved` (no header button). It asks first, with the tag `GIT`, when the file still has `<<<<<<<` or `>>>>>>>` lines: `{name} still has {n} conflict blocks. Mark it resolved anyway?` (`a conflict block` for one) / `Git takes the file as it is, markers and all.` / `Mark resolved`. A tab with unsaved edits says `Save {name} first: git marks the file resolved as it is on disk.` (status, error) instead. A file one side deleted asks `{name} was deleted on one side and changed on the other.` / `Keep file keeps it as it is on disk. Delete file deletes it.` with `Keep file` (primary), `Delete file` (ghost) and `Cancel`.
  - A click opens the file.
- **Unreadable folders** (added 2026-11-16, ADR 0014 decision 3 amended): between the Commit row and the sections (shown with no changes too), one block per reason git gave for `could not open directory`: `Git couldn't read 1 folder ({reason}). Files under it are not listed.` (`{n} folders` / `under them` for more) in 12px warn, then `Git's own words are in Output › Git.` in 12px text.muted. On Windows, when the reason has `too long`, an outlined inline pill `Turn on long paths for this repository` (disabled while git works). It asks first, tag `GIT`, Enter confirming: `Turn on long paths for this repository?` / `Sets core.longpaths in this repository's own settings, so git reads paths longer than 260 characters. Other tools may still fail on those files.` / `Turn on`. Done: status `Long paths are on for this repository`, and the list is read again.
- **Diverged pull** (added 2026-11-16, ADR 0014 decision 8 amended): Git: Pull on a branch that has commits its upstream hasn't and the other way round asks, tag `GIT`, Enter not answering: `{branch} and {upstream} have diverged ({a} and {b} commits).` (`1 commit each` when both are 1) / `Merge joins them in a merge commit. Rebase puts its {a} commits on top of {upstream}. A conflict stops either one for you to resolve.` with `Merge` (primary), `Rebase` (ghost) and `Cancel` (ghost; Esc and a click outside too). The status bar says `{branch} and {upstream} have diverged` meanwhile. Done: `Pulled and merged` / `Pulled and rebased`; stopped on conflicts: `git: The pull stopped on conflicts: resolve them in Source control. See Output › Git.` (error), and the banner shows.
- **Colours:** M amber (warn), A and U mint, D and conflicts red (error), R and C blue (link).
- **States:**

| State | Exact UI text |
|---|---|
| Checking | `Looking for git…` |
| No git | Micro `NO GIT`; `Git wasn't found on PATH.` `Install Git (git-scm.com), then open the folder again.` |
| Too old | Micro `GIT TOO OLD`; `Git {v} is older than 2.25, which AtomaCode needs.` `Update Git, then open the folder again.` |
| Not a repository | Micro `NOT A REPOSITORY`; `This folder isn't in a git repository.`; detail `git init` |
| Not trusted (§4.22) | Micro `RESTRICTED`; `Git is off until you trust this folder.` `A repository's own settings can name programs git runs, so AtomaCode runs no git in a folder you haven't trusted.`; outlined pill `TRUST THIS FOLDER` (opens the trust question). No git command has run. |
| No changes | `No changes.` |

**Files tree.** A changed file's name takes its status colour, and its letter shows at the right, before the dirty dot.

**Gutter.** In the 4px lane at the gutter's left edge:
- a 3px bar, mint for added lines and blue (glyph.local) for changed ones;
- a red wedge at the top of the line below deleted lines.

It compares against the index, line breaks as LF, redone 300 ms after the text last changed. Untracked files have none.

**Conflict blocks** (added 2026-11-16). In a file git lists as conflicted, each complete block gets full-width bands under the text, over the caret's band: the current side GLYPH_LOCAL at 12%, its `<<<<<<<` line at 30%; the incoming side LINK at 12%, its `>>>>>>>` line at 30%; a diff3 base (`|||||||` to `=======`) and the `=======` line TEXT_MUTED at 12% and 30%. Markers in a file git doesn't list get no bands. The Git menu and the palette have `Accept current change`, `Accept incoming change`, `Accept both changes`, `Next conflict` and `Previous conflict` (no default keys). Status messages: `Accepted the change from {name}` / `Accepted both changes, {current} first`, then `{n} conflicts left.` or `No conflict left: save, then mark the file resolved.`; `Conflict {k} of {n}` (Next and Previous go round the file); refusals `No complete conflict block at the caret.`, `No complete conflict block in this file.`, `Git lists no conflict in this file.`

**Branch chip.** In the status bar, after the link chip: the branch, then `↑{ahead}` and `↓{behind}` when not zero. The tooltip is `Branch {b} · tracking {upstream}` (or `· no upstream`), then `Click to show Source control.`

**Refreshing:** 300 ms after files change, after each git action, and when the window gets focus.

**Output:** git's own output (hooks, errors) goes to an Output channel named `Git`. Since 2026-11-16 (ADR 0014 decision 2 amended) that is all of it, stdout and stderr, on success and failure; status warnings once each time they change. A failed action's status (error colour) is `git: {line} See Output › Git.`, `{line}` being stderr's first `fatal:` or `error:` line, else its last line that isn't a `hint:`, else stdout's last line.

### 4.32 File operations, menus and buttons (owner request, 2026-11-14)

**Why:** every action used to be reachable only from a shortcut or the palette. Each one now also has a visible place to click. All labels take their titles and shortcuts from the command registry (§4.20) and the keymap (§4.22).

**Menu bar.** In the header band, right of the notch: `File Edit View Go Run Git Agent Help`, egui menus. Each item is a registry command with its effective shortcut on the right. `commands::MENUS` lists them. The command field follows the menus and is left out when under 140px wide.

**Edit menu: Undo, Redo, Cut, Copy, Paste, Select all (M16a).** They are registry commands (`undo`, `redo`, `cut`, `copy`, `paste`, `select_all`), in the palette too. Each one acts on the code view, which takes the focus, as if its key had been pressed there. The keys themselves (Ctrl+Z, Ctrl+Y, Ctrl+X, Ctrl+C, Ctrl+V, Ctrl+A) stay the code view's own and are only shown beside the items: bound in the keymap, they would be taken from every text field. `Toggle block comment` (`toggle_block_comment`, Shift+Alt+A, §4.29) works the same way and sits after `Format document` (2026-11-16).

**Help menu and the help pages (user study item help-01, 2026-11-18).** The Help menu is `Help: Getting started`, `Help: User guide`, `Open keyboard shortcuts`, a separator, `Show all commands`, a separator, `Restart language server` and `Download Roblox type definitions`. The two help commands (`help_getting_started`, `help_user_guide`, no default keys) are in the palette too.
- **Where the text comes from.** `docs/GETTING_STARTED.md` and `docs/USER_GUIDE.md` are built into the program with `include_str!` (`help.rs`), so the pages need no file beside the exe and always match the version that runs.
- **The page.** It takes the place of the code, as an extension's page does (§4.33), with or without a folder; the tab strip is hidden while it shows. A header row holds the title `Help` (20px semibold), a pill per page (`GETTING STARTED`, `USER GUIDE`; the shown one primary, the other outlined) and a × at the right (`Close this page (Esc)`). Below a hairline: a list of the page's `##` and `###` headings on the left (28% of the width, 150 to 240px; `ON THIS PAGE`; `###` entries 12px further in and in the small size), a 1px line, and the page itself in the rich Markdown view (`markdown.rs`, as an extension's README), at most 860px wide.
- **Moving around.** A heading in the list scrolls the page to put it at the top. PageUp and PageDown move a screen less 40px, Home and End to either end, while nothing outside the page has the keyboard (a text field, the terminal) and no sheet is over it. Esc or the × closes the page; while a sheet (an egui Modal: the trust question, Settings, a confirmation) is up, Esc is the sheet's and the page stays. Opening a file or a folder closes the page, and so does another tab becoming the active one (Ctrl+Tab, a new file, a tab closed), since the page would hide it; an extension's page (§4.33) closes the same ways (2026-11-18).
- **Links.** A link to a heading (`#run-and-build`) or to the other page (`USER_GUIDE.md`, `USER_GUIDE.md#settings`) opens it there; a web link opens in the browser; a link to any other file does nothing. A test follows every such link in both pages.
- **Screen readers.** Each block of a rich Markdown view is a node: a heading as a heading, the rest as a label carrying its text.
- **First start.** With no settings file, no folder from last time and no folder given, AtomaCode opens Getting started once, and keeps a mark (`getting-started-shown`) in the state folder so it doesn't again.
- **Empty states.** Both heroes (no folder, and a folder with nothing open) end with a `Getting started` link, 16px below their last item, that opens the page.

**Agent button.** An `AGENT` pill at the header's right end. It opens and closes the agent window, §4.35 (outlined when closed, primary when open). Tooltip: `Talk to an agent: Claude, Codex, Gemini (Ctrl+Alt+B)`.

**Build and Run buttons (ADR 0021).** Two outlined pills left of `AGENT`, in the order `BUILD`, `RUN`, `AGENT`, `SETTINGS`. Tooltips: `Run the build task (Ctrl+Shift+B)` and `Run the project, or the open file (F5)`. The menu bar and the command field end 16px left of `BUILD`. `SETTINGS` (owner request, 2026-11-15) is at the far right: outlined, primary while the Settings window is open (§4.36); tooltip `Every setting, in a window of its own (Ctrl+,)`; a click opens or closes the window.

**Panel toggles.** At the status bar's right end, three 22px icon buttons: side panel, bottom panel and agent panel. Each is filled while its panel shows. Tooltips give the command title and key.

**Files toolbar.** In the Files label row, right-aligned: New file, New folder, Refresh and Collapse all, as 22px icon buttons (`paint::Icon`).

**Name field.** New file, New folder and Rename open a text field in the tree.
- For a new item, it appears first in the target folder: the cursor's folder, the cursor's file's folder, or the root. That folder expands.
- For a rename, it replaces the row and starts with the current name.
- Enter or clicking away takes the name. Esc cancels and returns focus to the tree.
- A new file's name may contain `/` to create folders on the way. A rename takes one name only.
- Refused names: empty, `.`, `..`, `< > : " | ? *`, control characters, and a trailing dot or space.
- An existing name is never overwritten. A new file opens in the editor.

**Right-click menus.**
- On a file: `Open`.
- On a folder: `New file…` and `New folder…`.
- Then on both: `Reveal in File Explorer` (Finder on macOS; `Open containing folder` on Linux), `Open in terminal`, `Cut`, `Copy`, `Paste`, `Duplicate`, `Copy path`, `Copy relative path`, `Rename…` (F2) and `Delete` (Delete).
- On the tree's empty space: New file, New folder, Paste, reveal, Open in terminal, Refresh and Collapse all folders.
- On a tab: `Close`, `Close others`, `Close to the right`, `Close all`, `Copy path`, `Copy relative path`, `Reveal in Files` and reveal in the file manager.
- Closing several tabs closes the clean ones only. The status bar then says `{n} tabs with unsaved changes stayed open.`

**Drag and drop.** Drag a row onto a folder (or onto a file, meaning its folder; or onto empty space, meaning the root) to move it there. The target folder gets a 1px mint outline. The name follows the pointer. A folder can't move into itself, and a taken name is refused.

**Keys in the focused Files tree:** F2 renames, Delete deletes, Ctrl+X / Ctrl+C / Ctrl+V cut, copy and paste. Cut and Copy also put the path on the clipboard. A paste copies to a free name (`name copy.ext`, `name copy 2.ext`, …); a paste after Cut moves.

**Delete sheet.** Micro `DELETE`. Title `Delete {name}?`. Body `The file goes to the Recycle Bin, where you can restore it.` (`folder` for a folder; `Trash` outside Windows). Buttons `Cancel` and `Move to Recycle Bin`. Clean tabs of what was deleted close. Dirty ones stay open with DELETED ON DISK.

**Tabs follow.** A rename or move updates the tabs of the file, or of the files inside the folder. Text, undo history and unsaved edits are kept, and the language server reopens them under the new path.

**New commands:**

| Command | Key | Notes |
|---|---|---|
| New file / New folder | Ctrl+N / — | The name field in the Files tree. With no folder: `Open a folder first.` |
| Open file… | — | The OS dialog. With no folder, its folder opens first. |
| Save as… | Ctrl+Shift+S | The tab becomes the new file. Refused when that file is open with unsaved changes. |
| Close other tabs, Close all tabs | — | Clean tabs only, as above. |
| Rename file… | — | Reveals the active file in Files and opens the name field. |
| Reveal active file in Files / in the file manager | — | |
| Copy path / relative path of active file | — | |
| Exit | — | Quits through the usual close handling (hot exit, §4.22). |

**"Nothing open" hero.** Under the body text: outlined `NEW FILE`, `OPEN FILE` and `GO TO FILE` buttons.

**Status messages:** `Renamed to {name}`, `Moved {name} to {folder}`, `Copied to {name}`, `Moved {name} to the Recycle Bin`, `Copied the path`, `Copied the relative path`. Errors are the operation's sentence, such as `{name} already exists.` or `Couldn't rename {name}: {os error}`.

### 4.33 Extensions view (ADR 0020, owner request, 2026-11-14)

The fifth side view: `Extensions (Ctrl+Shift+X)`. Its glyph is three 5px blocks in an L with a fourth lifted off the corner. It is the one side view that works with no folder open.

**Search field.** At the top, 12px side padding, 8px above and below: a single-line field with the hint `Search Open VSX`. With fewer than two characters in it, the view shows what is installed; with two or more, the search results.

**Installed: header.** The same padding:
- a micro label `INSTALLED · {n}` in text.muted;
- 6px below it, an outlined inline pill `INSTALL FROM VSIX…`. While a file is being installed it is disabled and reads `INSTALLING…`.

**Installed: empty.** Under the header, in small text.secondary: `An extension adds a language: its file types and its colours. AtomaCode reads VS Code extensions and never runs their code. Search above, or install a .vsix file.`

**Results.** A search goes out when typing has rested for 500 ms.

| State | Micro label, text.muted |
|---|---|
| Waiting for the rest or the answer | `SEARCHING OPEN-VSX.ORG…` |
| Results, all shown | `OPEN-VSX.ORG · {n}` |
| More than the 30 shown | `OPEN-VSX.ORG · FIRST {n} OF {total}` |
| None | `NO EXTENSIONS FOUND ON OPEN-VSX.ORG` |
| Failed | no label; the reason in small error text, such as `Open VSX couldn't be reached: {curl's message}` |

A result row is laid out as an installed row:

| Line | Text | Style |
|---|---|---|
| Name | `displayName`, else `name` | body semibold, text.primary |
| Id | `{namespace.name} · {version} · {count} downloads`, the count as `999`, `324.8K` or `7.7M` | small, text.muted |
| Description | it wraps | small, text.secondary |
| Notes | `Its publisher isn't verified by Open VSX.`; `Deprecated by its publisher.` | small, warn |
| Action | `INSTALL`; `UPDATE` when another version is installed; disabled `INSTALLED`; disabled `INSTALLING…` | outlined inline pill, 4px below |

**A row per extension,** in folder-name order, each under a 1px line.hairline, with the header's padding:

| Line | Text | Style |
|---|---|---|
| Name | `displayName`, else `name` | body semibold, text.primary |
| Id | `{publisher.name} · {version}` | small, text.muted |
| Description | as the manifest gives it; it wraps | small, text.secondary |
| What is used | `Languages: {ids}`, or `Grammars: {n}`, or `Nothing AtomaCode uses yet.` | small, text.secondary |
| Code note | `Has code that AtomaCode doesn't run.`, only for an extension with `main` or `browser` | small, warn |
| Action | outlined inline pill `UNINSTALL`, 4px below | |

**Colour themes (ADR 0020 decision 8).** An installed extension with themes has, for each one, 4px below the lines above: a small text.secondary line `Colour theme: {label}`, and an outlined inline pill `USE`. For the theme in use the pill is disabled and reads `IN USE`. An extension with themes and nothing else reads `Colour themes: {n}` on its "what is used" line.

While a theme is in use, the header has, 8px under the install pill: `Colour theme: {label}` in small text.secondary, and an outlined inline pill `USE ATOMACODE'S COLOURS`.

**Status messages:** `Using {label}.` (the rest of the window turns to the theme's kind at once); `Using AtomaCode's own colours.`; `{label} couldn't be loaded. See Output › AtomaCode.`

**Programs (ADR 0020 decision 3).** An installed extension that names language servers, formatters or tasks has, above its `UNINSTALL` pill, one small line for each with its whole command line (a task as `task {name}: {command}`), and one pill for all of them:

| State | Lines | Pill |
|---|---|---|
| Not allowed yet | `Wants to start: {command line}`, warn | `ALLOW` |
| Allowed | `May start: {command line}`, text.secondary | `STOP ALLOWING` |

For such an extension the "what is used" line reads `Language servers: {names}` or `Formatters: {n}` when it has no languages or grammars. After its install the status bar adds ` It names programs to start: allow them in the Extensions view.`

A built-in extension (ADR 0020 decision 11) comes after the installed ones. In place of the pill it has `Built into AtomaCode.` in small text.muted. `INSTALLED · {n}` counts the installed ones only, and the empty text shows while only built-in ones are listed.

The list scrolls.

**Icons and the name (ADR 0020 decision 13, owner request, 2026-11-15).** Every row, installed or a result, starts with the extension's icon in a 32px square at the left of its name and id lines: the picture, whole and centred, once it has loaded; until then, and for an extension with no icon, the Extensions glyph in text.gutter on a bg.raised square. An icon is asked for when its row comes into view. The name is a link: the pointing hand over it, the tooltip `Show its page`, and a click shows the extension's page. (Until 2026-11-15 nothing in a row was clickable except its pills.)

**An extension's page.** It takes the place of the code, tabs and all, with or without an open folder. It closes with its ×, with Esc while no field has the focus and no sheet is over it, when a file or a folder is opened, and when another tab becomes the active one (2026-11-18).

```
+--------------------------------------------------------------------------------+
| [icon]  Dracula Colorful                                     (20px semibold) × |
|  64px   nszihan.vscode-dracula-colorful · 2.2.2              (12px muted)      |
|         A vibrant variant of Dracula theme with…             (13px secondary)  |
|         24.4K downloads · updated 2026-10-23 · Apache-2.0    (12px muted)      |
|         [INSTALL] REPOSITORY  HOME PAGE  ISSUES                                |
|                                                                                |
| [DETAILS] [WHAT IT GIVES] [CHANGELOG]                                          |
+--------------------------------------------------------------------------------+
| the tab: the README with its pictures, at most 860px wide                      |
+--------------------------------------------------------------------------------+
```

- **Head,** bg.panel, padding 24 × 16, over a 1px line.hairline:
  - the icon in a 64px square, as in a row;
  - the name in 20px semibold text.primary; at the far right a 24px × in text.muted (text.primary on hover), tooltip `Close this page (Esc)`;
  - `{id} · {version}` in 12px text.muted; the description in 13px text.secondary;
  - **the facts,** in 12px text.muted, joined with ` · `: `{count} downloads`, `rated {4.5} by {n}` when it has ratings, `updated {yyyy-mm-dd}`, the licence. An installed extension's page has its licence, and `Built into AtomaCode` first for a built-in one;
  - in 12px warn, as they apply: `Its publisher isn't verified by Open VSX.`, `Deprecated by its publisher.`, `Has code that AtomaCode doesn't run. See What it gives.`;
  - **the buttons,** 6px below, 6px apart: for a search result a primary `INSTALL`, a primary `UPDATE` when another version is installed, a disabled `INSTALLED`, or a disabled `INSTALLING…`; `UNINSTALL` (outlined) when it is installed and not built in; then a ghost pill per place on the web, `REPOSITORY`, `HOME PAGE`, `ISSUES`, with the address as its tooltip. A click opens it in the browser.
  - **the tabs,** 12px below: `DETAILS`, `WHAT IT GIVES`, `CHANGELOG`; the one shown is the primary pill, the others outlined. A page with no README opens on `WHAT IT GIVES`.
- **The tab** scrolls, padding 24 × 16, its text at most 860px wide.
  - **While Open VSX is asked:** `Asking open-vsx.org…` in 12px text.muted. **When it can't answer:** the reason in 12px error.
  - **Details and Changelog:** the document as Markdown (§4.26's blocks), in a rich view:
    - a picture is on a line of its own, at its own size or the width its HTML asks for, never wider than the text. While it loads: `Loading the picture: {its words}` in 12px text.muted. When it can't be shown (a GIF, a WebP, an address that is not `https`): `Picture: {its words}`. A badge is left out;
    - a link to the web is link-coloured and underlined; over it the pointing hand and the address as a tooltip; a click opens it in the browser;
    - HTML is shown as its text, with its `<img>` as pictures.
    - With none: `It has no README.` or `It has no changelog.` in 12px text.muted.
  - **What it gives:**
    - the micro label `ATOMACODE USES`, then a block per kind, 6px apart: its name in 13px semibold text.primary and its lines in 13px text.secondary. The kinds, in order: `Languages` (`{name}: {file endings}`), `Colours for the code of` (the languages, and `and {n} grammars that others build on`), `Colour themes` (`{label} (dark|light)`), `Snippets for`, `Language servers` (`{name}: {command line}`), `Formatters`, `Tasks`, `Problem matchers` (`$name`). With none: `Nothing AtomaCode uses yet.`;
    - for an installed extension, its colour themes with `USE` or `IN USE`, and its programs with `ALLOW` or `STOP ALLOWING`, as in its row;
    - 16px below, when there is any: the micro label `FOR VS CODE ONLY`, the sentence `AtomaCode reads an extension's data and runs none of its code, so these do nothing here.` in 12px text.secondary, and a 12px text.muted line each: `Its program code`, `{n} commands`, `{n} settings`, `{n} keyboard shortcuts`, `{n} menu entries`, `{n} views`, `{n} debuggers`, `{n} icon themes`, `{n} task types`, `{n} custom editors`, `{n} notebook types`, `{n} walkthroughs`.

**Status messages:** `Installing {file or id}…`, `Installed {id} {version}.` (for a file, with ` AtomaCode uses its data; its code doesn't run.` when the extension has code), `Couldn't install {file or id}: {reason}` (also a row in Output › AtomaCode), `Uninstalled {folder}.`, `Couldn't uninstall {folder}: {reason}`.

**Commands:** `Show extensions` (Ctrl+Shift+X, View menu), `Install extension from VSIX…` (File menu).

### 4.34 Run, test and debug marks, and the Debug tab (ADR 0021, owner request, 2026-11-14)

This is a first cut built to work, not a designed one: the Debug tab uses egui's stock rows and the header's pills. It needs a design pass.

**The strip left of the line numbers** (8px, from x = 4 to 12 of the gutter) holds one mark per line, 8px from the gutter's left edge. When several apply, the first in this list is drawn:

| Mark | Shape | Colour | Meaning |
|---|---|---|---|
| Stopped line | a right-pointing arrow, 7 × 8px | accent | The debugged program is stopped here. The whole line also has an accent band at 18% strength, over the gutter too. |
| Breakpoint | a filled circle, 4px radius | error | Set with F9 or a click in the strip. |
| Light bulb | a filled dot, 3px radius | warn | Code actions (§4.28). |
| Test passed | a tick | accent | From the last test run. |
| Test failed | a cross, 6px, 1.6px stroke | error | From the last test run. |
| Test skipped | a ring, 2.5px radius, 1px stroke | text.gutter | From the last test run. |

Each mark has its own shape, so colour is never the only sign. A click in the strip sets or clears a breakpoint on that line; it also places the caret there, as a click in the gutter always did.

**The Debug tab** is the bottom panel's fourth tab, after `TERMINAL`.

- **Header,** after the tab labels: the state in small text.secondary, then five inline pills. A pill that doesn't apply is drawn disabled.
  - State: `Nothing is being debugged`, `Starting {program}`, `Running {program}`, `Stopped: {reason}`, `{program} ended with code {n}`, `{program} ended`.
  - Pills: `CONTINUE` (reads `PAUSE` while the program runs), `STEP OVER`, `STEP IN`, `STEP OUT`, `STOP`. Tooltips name the keys.
- **Body,** 12px side padding, three columns at 26%, 34% and 40% of the width:
  1. **Call stack:** a micro label, then a row per frame, `{function}   {file}:{line}`. The shown frame is selected. A click shows that frame's place in the editor and its variables.
  2. **Variables:** a group per scope with its name in small semibold text.muted and a `⌄` or `›` mark. Under it, a row per variable: `{name} = {value}   {type}`, the name in text.secondary, the value in text.primary, the type in text.muted. A variable with parts has a `›` mark and opens on a click; its parts are indented 12px a level. A group that is costly to read opens on a click.
  3. **Console:** what the program and the debugger printed, in the code font one size down, errors in the error colour; it follows the newest line. Under it, a one-line field with the hint `Evaluate an expression`. Enter sends it; the console shows `> {expression}` and then the value.
- **Empty,** with no session: `Start debugging with Ctrl+F5. F9 sets a breakpoint on the caret's line.` centred, in body text.secondary.

**Status messages:** `Debugging {program}`; `The program ended.` or `The program ended with code {n}.` (an error for a code other than 0); `{program} doesn't exist. Build it first, or name the program in .atomacode/launch.toml.`; `The build failed: nothing to debug.`; `No debugger was found on PATH. Install lldb-dap (it comes with LLVM) or gdb 14 or newer.`; `A program is already being debugged. Stop it first (Shift+F5).`; for tests, `Tests: {n} passed, {n} failed, {n} skipped` (an error when one failed).

**Header pills.** `BUILD` and `RUN` are in §4.32.

**Commands,** all in the Run menu: `Run` (F5), `Run build task` (Ctrl+Shift+B), `Run task`; `Test: Run the test at the caret` (F6), `Test: Run the tests in this file` (Shift+F6), `Test: Run all tests` (Ctrl+Shift+F6); `Debug: Start debugging` (Ctrl+F5), `Debug: Stop` (Shift+F5), `Debug: Step over` (F10), `Debug: Step in` (F11), `Debug: Step out` (Shift+F11), `Debug: Toggle breakpoint` (F9).

### 4.35 The agent window (ADR 0022, owner request, 2026-11-15)

**Status:** built on 2026-11-15, from the owner's direction ("a new window where you can assign tasks to agents, edit the code that they output"; it replaces the agent panel). The layout is the builder's first cut and waits for the owner's review.

**The window.** A second OS window titled `AtomaCode Agents`, with AtomaCode's icon.
- It opens 1280 × 780 and is never smaller than 820 × 480. The session keeps its size and whether it was open.
- The `AGENT` pill, the status bar's third toggle and Ctrl+Alt+B open it in front with the composer focused, and close it. Ctrl+Alt+B closes it from inside too. Closing it stops no agent.
- Where a second window can't be opened, egui shows it as a floating window inside the main one.
- Three columns between 1px line.hairline rules, over a 24px footer.

```
+--------------+-------------------------------+--------------------------------------+
| TASKS  [NEW] | (o Claude v)  thread title    | [] Inventory.luau     OPEN IN EDITOR  SAVE |  36
| o title      |                               | CHANGED IN THIS THREAD . 2 FILES      |
|   Claude.Idle|  transcript (§4.26)           | [] Inventory.luau  src                |  26 a row
| EARLIER      |                               | [] Shop.server.luau  src              |
| o title      |                               |--------------------------------------|
|   Codex.2 h  |                               |    7  -- Whether `count` ...          |
|              |  [ composer               ]   |    8  function Inventory.has(...)     |
+--------------+-------------------------------+--------------------------------------+
| the last status message                                                              |  24
+--------------------------------------------------------------------------------------+
```

**Tasks column** (left; 230px, 180–360px; bg.panel).
- **Top row,** 36px: the micro label `TASKS`, and at the right the primary pill `NEW TASK`. It starts a new thread with the agent last used; the thread on screen keeps running if its agent is live. Tooltip: `A new thread: pick an agent, then say what it should do`.
- **Rows,** 44px each: a 6px state dot at x 16, the title in 13px (text.primary when selected, else text.secondary), and under it `{agent} · {state}` in 11.5px text.muted. The selected row has a bg.pill fill; a hovered one bg.raised.
- **Live threads first:** the one on screen, then the ones in the background. Their states:

  | State | Dot | When |
  |---|---|---|
  | `Needs you` | warn | a permission question is open |
  | `Working` | accent | a turn is running |
  | `Done` | text.primary | a background thread's turn ended since it was last shown |
  | `Stopped with an error` | error | the turn failed, or the agent went away |
  | `Idle` | text.muted | otherwise |

- **`EARLIER`,** a micro label, then the folder's saved threads that are not live, newest first: a 1px ring for the dot, and `{agent} · {relative time}`.
- **A click** shows the thread. **A right click** has `Delete thread…`; it is disabled, with `Stop the turn first`, while that thread's turn runs.
- **Empty:** `No threads in this folder yet.`, or with no folder `Open a folder to give an agent a task.`
- **Giving a task** is: `NEW TASK`, an agent on the chip (or `New thread in a worktree` in its menu), and a message.

**Conversation column** (middle; what is left, bg.panel): §4.26.

**Code column** (right; 44% of the window at first, at least 280px; bg.code).
- **Header,** 36px, bg.panel: the file glyph and the file's name, with ` •` while it has unsaved edits. At the right `SAVE` (primary while there are unsaved edits, else disabled) and the ghost pill `OPEN IN EDITOR` (tooltip `Show this file in the main window`). With no file: the micro label `CODE`.
- **The list,** when the thread changed files: the micro label `CHANGED IN THIS THREAD · {n} FILES`, then a 26px row per file, newest turn first, at most five rows before it scrolls. A row has the file glyph, the name, and the folder in 11.5px text.muted; a file the thread deleted reads `deleted` and can't be picked. A rejected file is not listed. The picked row has a bg.pill fill.
- **The code view:** the picked file, in a second view of the editor's own buffer (ADR 0022 decision 4).
  - Picking a file opens it as a tab of the main window too, and both views go to its first changed line, which has the jump band.
  - It edits like the main code view (§4.12, §4.29): typing, selections, undo, folding, the same colours. An edit in either window is in both.
  - The gutter marks the lines the thread changed (the git gutter's bars, §4.31), against the text from before its first change. They follow the text once it has rested 300 ms. A file over 20,000 lines gets none.
  - Ctrl+S in the window, or `SAVE`, saves it as the Save command does.
  - A tool card's location link, a Changes card's `Open`, and Follow show their file here.
- **Empty:** `The files this thread changes show here.`, or with a list `Pick a file to read and edit it here.`
- When the file's tab is closed in the main window, the column empties.

**Footer,** 24px: the window's last status message for 10 seconds, in 12px text.secondary, or the error colour for an error.

**Confirmations.** `Reject file`, `Restore all` (§4.26), `Delete thread…` and the worktree strip's `Remove` ask in this window, in the sheet of §4.19.
- Delete: label `DELETE`, title `Delete the thread “{title}”?`, body `Its conversation, its checkpoints and its worktree go. The files it changed in this folder stay as they are.`, buttons `Cancel` and `Delete`.
- Remove (ADR 0016, amended 2026-11-16): label `REMOVE`, title `Remove the worktree?`, body `{n} files changed there since the last Apply to folder will be deleted with it. The conversation stays.` (`and never applied to the folder` before the first Apply; `Everything in it has been applied.` or `It holds no changes.` when there is nothing). Buttons from the right: `Remove worktree` (danger), `Apply, then remove` (outlined, only when something isn't applied) and `Cancel`. Enter answers nothing. The count comes from a snapshot taken on the click; if it fails, no sheet opens and the status says `Couldn't read the worktree, so it stays: {error}`. The answer acts only on the thread it was asked about: if another thread is shown by then, nothing is removed and the status says `Another thread is shown now, so no worktree was removed` (red).
- Closing the window drops an open question, and so does opening another folder (Remove's and Reject's questions, whose answers would act on the new folder's thread).

**Status messages:** `Deleted the thread`; `Couldn't delete the thread: {error}`.

#### What came from Claude Code+ (ADR 0025, 2026-11-19)

The layout waits for the owner's review, as the rest of the window does.

- **Tasks:** under `New task`, three pills switch the page: `Threads`, `Board`, `Automations`. Then a search field (small text). Rows: pinned first (`Pinned · ` before the muted line), then live by Needs you, Stopped with an error, Done, Working, Idle, then `Earlier`. A side chat is `↳ title`, right under its thread. Rename edits the row in place (Enter keeps, Esc drops). `Show archived (n)` is a ghost pill at the end.
- **Header:** a `Thread ▾` chip on the right: Side chat, Set goal…, Export…, then under a caption `Git, in this folder`: Commit all…, Pull, Push, Create pull request.
- **Strips under the header,** 32px each, when they apply: Find (field, `n of m`, Previous, Next, Close); Goal (the goal, `Keep going: on|off`, Clear) or its edit box; Commit (message, Commit all, Cancel).
- **Transcript:** a finished turn's steps fold under a small muted `▸ Worked for 1m 12s · 7 steps` row at the first step; `▾` when open. Find marks a matching item with a 2px bar left of it, accent for the current match. A message shows a 24×18 `···` box at its top right while hovered; its menu is Copy, Edit and resend, Fork from here, Revert files to here….
- **Composer:** above the field, a subagents line (micro label, the first title) and one row per queued message (`Queued n`, its first line, Edit, Remove). In the chip row, after the images: attached files (`name ×`), the comments chip (warn dot, `n comments ×`), then `Attach`. Beside Stop: `Working for …` in caption text.
- **Code column:** `Code` and `Diff` pills before `Open in editor`. In Diff, a 30px strip with `Last turn` and `All turns`, then 18px mono rows with the new line's number; a hovered row is raised and a click opens a comment field under it. A commented line has a warn dot at its right.
- **Side by side:** the Code column's place shows the other thread: a 36px header (state dot, `title · agent · state`, Show, Close) and its transcript, without the `···` menus.
- **Board:** the page's title and a line, a field and `Add`, then five equal columns (`To do · n` …), each card a surface tile with the text and pills: Start, Done (To do); Open, Done (Running, Needs you, Review); Reopen (Done); Delete.
- **Automations:** the title and a line saying they run while Atoma Code is open, a form tile (Name, Prompt, Every / Daily at, `Each run continues the same thread`, Add automation), then a tile per automation (dot, name, `agent · every 30 min · ran 5 min ago`, the prompt, Run now, Pause/Resume, Open last run, Delete).

#### The new look (ADR 0027, 2026-11-19)

This replaces the layout above where they differ; what each control does is unchanged. It waits for the owner's review.

- **Controls:** radius 7 (cards 12, the composer 14), labels in sentence case in the UI face at 12px, 16px line icons at 1.3px. No uppercase micro labels in this window. Icon buttons are 28px with a tooltip; the active one has a raised fill.
- **Surfaces:** the rail, the conversation and the pages on bg.code; the Threads column, the composer and the Environment card on bg.panel, the two cards with a hairline. No rule between columns.
- **Rail,** 48px: the mark (20px), then Threads, Inbox, Board, Automations, a 10px gap, GitHub, Usage, All folders, Remote access. A warn dot on Inbox while a thread needs you.
- **Threads column,** 264px (232 to 400): the folder's name (semibold 15) and a search button; a `New thread` row; 30px rows with a rounded fill inset 8px (raised when selected, track on hover), a 7px state dot or a ring, the title, and a muted word at the right (`Working`, `Needs you`, `Done`, or the age). Groups `Pinned`, `Threads`, `Earlier` (8, then `Show n more`). Side chats and workers are indented 14px.
- **Bar,** 44px: the thread's name (semibold 13) at 18px; at the right find, terminal, side panel, `···` (the Thread menu).
- **Column:** the transcript, the strips and the composer share a centred column, at most 760px, at least 16px from the pane's edges.
- **Composer card:** chips for what goes with the next message; the field without a frame; then `+` (Attach files…, Snap a picture of, Follow), `Following` while on, and at the right the usage, `Working for …`, `n queued`, `Queue`, and the 28px round button: an up arrow to send, a square to stop (error fill on the second press). Under the card, without borders: the mode chip (warn when it isn't the agent's ask mode) at the left; the options and the agent chip at the right.
- **Options row** (amended 2026-11-19), 6px under the card, wrapping with 14px between fields and 6px between lines, each field 26px: a muted 12px name, 6px, then the control on bg.track at radius 7. Menu: the value and a chevron (a warn line and warn text for a mode that isn't the ask mode). Levels: a segment per level, the current one on bg.pill. Switch: 30x18, accent when on. Menu rows: the name at 13px over the agent's description at 11.5px muted. The agent chip is top right.
- **Environment card,** 300px, 12px from the window's edge, as tall as its rows: `Environment` (Changes with the file count, Local or Worktree with the folder, the branch, Commit & push), `Tools` (Terminal, Browser), `Other threads`, `Subagents`, `Usage` when they apply, `Editor` (Editor view, Main window). Hidden while the Code column is open or the pane is under 780px.
- **Notice:** a raised card at the top centre for 10 seconds, error text and line for an error.

### 4.36 The Settings window (ADR 0023, owner request, 2026-11-15)

**Status:** built on 2026-11-15, from the owner's direction ("a window opens with every setting you'd need for customization or the IDE itself"). The pages and the layout are the builder's first cut and wait for the owner's review.

**The panel** (amended 2026-11-15, the owner's word: a panel, not a window, with the background darkened). Over the main window, in the middle; everything behind it under black at 55%. bg.surface, a 1px line.strong border, the window shadow.
- It is 920 × 680, and stays 24px from the window's edges in a smaller window. It is not kept in the session.
- **Title row,** 36px: the micro label `SETTINGS` in text.muted at x 16; at the right a 28px × in text.muted (text.primary on hover), tooltip `Close (Esc)`; a 1px line.hairline under it.
- Esc, the ×, or a click on the darkened window closes it. While a shortcut is being recorded Esc only stops the recording. While it is open the main window takes no shortcut but `Open settings`.
- `Open settings` (Ctrl+,, File menu, the `SETTINGS` button at the header's right end) opens and closes it.

```
+----------------+--------------------------------------------------------------+
| [Search settings]| Appearance                                        (17px semibold)
|                |--------------------------------------------------------------|
| | Appearance   | Light or dark                                (13px semibold) |
|   Editor       | AtomaCode's own look. It changes at once. (12px secondary) |
|   Saving       | [AS THE SYSTEM] [LIGHT] [DARK]                               |
|   Files        |--------------------------------------------------------------|
|   Languages    | Zoom                                                         |
|   Terminal     | The size of everything in the window.                        |
|   Agents       | [−] 1.0 × [+]                                                |
|   Discord      |                                                              |
|   Keyboard     |--------------------------------------------------------------|
|   Trust        | …                                                            |
|   About        |                                                              |
+----------------+--------------------------------------------------------------+
| A change is saved at once, to settings.toml.                                  |  24
+--------------------------------------------------------------------------------+
```

**Page column** (left; 190px; bg.panel; 12px padding).
- **Search field** at the top, hint `Search settings`.
- **A row per page,** 26px: the name in 13px at x 10. The chosen page has a bg.pill fill, a 2px accent bar at its left edge and text.primary; the others are text.secondary, with bg.raised on hover. A click chooses the page and empties the search.
- Pages, in order: `Appearance`, `Editor`, `Saving`, `Files`, `Languages`, `Terminal`, `Agents`, `Discord`, `Keyboard`, `Trust`, `About`. (`Files` added 2026-11-16, user study item B5; `Discord` 2026-11-18, ADR 0024.)

**The page** (right; bg.surface; it scrolls).
- **Title:** the page's name in 17px semibold, padding 20 × 10.
- **A setting** is a block between 1px line.hairline rules, padding 20 × 10: its name in 13px semibold text.primary, one sentence in 12px text.secondary, then its control.
  - **A switch** for on or off: 30 × 16, square. On: accent track, a 12px bg.code knob at the right. Off: bg.pill track, a text.muted knob at the left. The focus ring when focused.
  - **A row of pills** for one of a few values: the value in use is the primary pill, the others outlined.
  - **A stepper** for a number: `−`, the value with its unit in 13px mono, `+`. A pill that would leave the range is disabled.
  - **A text field,** 360px, in 13px mono, with the default as its hint. It is written when the field loses the focus.
  - **`This folder's own settings file sets this, and wins here.`** in 12px warn, under the control, when the open folder's file has the key. When the folder isn't trusted and the key is one its file can't set until then (`editor.font`, `window.font`, and the `[lsp]`, `[format]`, `[agents]`, `[terminal]` and `[discord]` keys; `settings::needs_trust`), it reads `This folder's own settings file sets this; it applies once you trust the folder.` in 12px secondary instead, since the user's value is the one in use (ADR 0007, amended 2026-11-15).
- **With a search,** the page shows every setting whose name, sentence, key or page matches, each under its page's micro label, and a count: `{n} settings`, `1 setting`, `No setting matches`.
- **A settings file that can't be read:** the micro label `SETTINGS.TOML HAS A MISTAKE` in error, `Line {n}: {message}`, `Until it is fixed in the file, nothing here can be changed.`, and the outlined pill `OPEN SETTINGS.TOML`. Keyboard, Trust and About stay.

**What each page adds below its settings.**
- **Appearance:** `Colour theme of the code`: a row per theme of the installed extensions, with the pill `USE` (or a disabled `IN USE`), the theme's name and its extension's; first `AtomaCode's colours`. With no theme installed: `No installed extension has a colour theme. The Extensions view finds them.`
- **Languages:** `Language servers`: a block per server: its switch, its name in 13px semibold, `not installed` in 12px warn when its program is not on `PATH`; then its command line in 12px mono text.secondary and its file endings in 12px text.muted.
- **Files:** two text fields, `Leave out` (`files.exclude`, hint `**/.git`) and `Don't follow changes in` (`files.watcher_exclude`, hint `**/node_modules/**, **/target/**`), then a note: `What .gitignore or .ignore leaves out is left out of Go to file and Search too; the Files tree shows it. Inside .git, only what Source control needs is followed.`
- **Terminal:** a note that the shell's arguments are `args` under `[terminal]` in the file.
- **Agents:** each agent's name, with `not installed` when so, and its command line in 12px mono; then the pill `OPEN SETTINGS.TOML`.
- **Keyboard:** a filter field (`Filter commands`), a sentence on what `Change` does, the pill `OPEN KEYMAP.TOML`, then a 38px row per command: its title at the left; at the right its keys in 12px mono (`—` for none), a ghost `RESET` when `keymap.toml` changed them, and the outlined pill `CHANGE`.
  - **`CHANGE`** turns to `CANCEL`, and the row says `Press the new shortcut. Esc leaves it as it is.` in 12px accent. A press with no Ctrl or Alt that is no function key is refused: `Hold Ctrl or Alt with it, or use a function key.`
  - A row whose keys another command has too: `The same keys also mean: {titles}.` in 12px warn.
- **Trust:** what trust allows, in one sentence; `{folder} is trusted.` or, in warn, `{folder} is not trusted.` with the pill `TRUST THIS FOLDER`; then the micro label `TRUSTED FOLDERS · {n}` and a row per folder: the pill `STOP TRUSTING` and the folder in 12px mono.
- **About:** `AtomaCode {version}`; a row per file (`Settings`, `This folder's settings`, `Keyboard shortcuts`) with the pill `OPEN`, which shows the file in the main window; then the settings folder and the state folder in 12px mono.

**Footer,** 24px, bg.panel: `A change is saved at once, to settings.toml.` in 12px text.muted, or what the last change said: text.secondary, or the error colour for an error (`…: the file has a mistake: …`, `Couldn't write …`).

---

## 5. States

| State | Exact UI text | Treatment |
|---|---|---|
| Window title | `AtomaCode` · `{folder} — AtomaCode` · `{file} — {folder} — AtomaCode` | Prefix `● ` while any buffer is dirty. |
| No folder open: editor | Micro `ATOMACODE`; title `Open a folder to start`; body `Edit the Luau files in a project folder and watch rustudio's Output live.`; pill `Open folder`; caption `Ctrl+O` | No-folder hero with the metal ring. The tab strip is hidden. |
| No folder open: Files tab | Micro `NO FOLDER`; `Open a folder to browse its files.`; outlined pill `Open folder` | Centred in the tree area. |
| No folder open: Instances tab | Micro `NO FOLDER`; `Open a folder to see its instance tree.` | Centred. |
| No folder open: status bar | `No folder` | Folder chip in text.muted. The link chip shows its real state. |
| Reading folder (over 150 ms) | `Reading folder…` | 14px loading orb row. Shows nothing under 150 ms. |
| Folder is empty | `This folder is empty.` | 13px text.secondary under the label row. |
| Subfolder unreadable | `Can't read this folder ({os error})` | One 12px text.muted child row. |
| Folder open, no file open | Micro `{FOLDER NAME}`; title `Nothing open`; body `Open a file from Files or a script from Instances.` | Small hero. The tab strip is visible and empty. |
| Non-text file clicked | Status: `{name} is not UTF-8 text. AtomaCode opens text files only.` | No tab opens. Shown for 3 s. |
| File unreadable | Status: `Couldn't open {name}: {os error}` | No tab opens. Error colour, 4 s. |
| Instances: reading sourcemap (over 150 ms) | `Reading sourcemap.json…` | Loading orb row. |
| Instances: no sourcemap.json | Micro `NO SOURCEMAP`; `sourcemap.json was not found in this folder.`; `rustudio writes it for the open project. The tree loads when the file appears.` | No legend row. The file is watched. |
| Instances: sourcemap unreadable | Micro `SOURCEMAP ERROR`; `sourcemap.json could not be read.`; `{parser message}` (12px mono text.muted); `Fix or regenerate the file. The tree reloads when it changes.` | No stale tree is kept. |
| Instances: loaded or changed | Root `name` as a micro label | The tree rebuilds in place and keeps expansion and selection by instance path. Legend row shown. |
| Instance script with no file | Tooltip `No file for this script in sourcemap.json` | Label text.muted, glyph at 40%, not clickable. |
| Instance script whose file is missing | Tooltip `File not found: {path}` | Same as above. |
| Script clicked | — | Opens the .luau file or activates its tab. |
| File open, clean | — | Active tab pill. × on hover. Tree label text.primary. |
| File dirty | — | 6px dot in the tab slot (× on hover). 5px dot on the tree row. Title gets `● `. Applied instantly while typing, with no animation. |
| Ctrl+S on a clean buffer | — | Nothing happens. |
| Saved | Status: `Saved {name}` | Mint check in the tab for 700 ms. The status message shows for 3 s. **(plan)** Protocol v1 is one-way, so AtomaCode never claims that rustudio picked the file up. |
| Own write seen by the file watcher | — | Ignored: the bytes on disk are compared with the hash of the last-saved bytes, so no banner appears. |
| Save failed | `NOT SAVED` · `Couldn't save {name}: {os error}` · `Your edits are still here.` · `Retry` | Wine banner. The tab stays dirty. Ctrl+S also retries. The banner clears on the next successful save. |
| Changed on disk, buffer clean | Status: `Reloaded {name} from disk` | **(plan)** Silent reload, as one undo step holding only the part between what the old and new text share at their start and end (ADR 0006, amended 2026-11-16). Carets and selections outside that part stay on their text; one inside it keeps its line, at the line's start, clamped. A primary caret at the very end of the file follows an append and is scrolled into view (tail -f), but only while the file's last row is on screen: a view scrolled away from the end keeps its scroll until it is scrolled back. Otherwise the scroll stays where it was. No banner, no ring. |
| Changed on disk, buffer dirty | `CHANGED ON DISK` · `{name} changed on disk.` · `You have unsaved edits.` · `Reload and discard` · `Keep mine` | `Keep mine` is the primary button. Amber ring on the tab. Background tabs get only the ring. |
| Reload chosen | — | Buffer replaced from disk, the same way as a silent reload. The banner hides. |
| Keep mine chosen | — | The banner hides and the buffer becomes dirty, so the next Ctrl+S overwrites the disk file. The banner returns only on a newer disk change. |
| Deleted on disk | `DELETED ON DISK` · `{name} was deleted on disk.` · `Close tab` · `Keep mine` | `Keep mine` marks the buffer dirty; Ctrl+S recreates the file. |
| Close a dirty tab | `UNSAVED` · `Save changes to {name}?` · `Your edits will be lost if you don't save.` · `Cancel` · `Don't save` · `Save` | Sheet. Enter = Save, Esc = Cancel, Alt+N = Don't save. |
| Quit with dirty files, hot exit on (default) | — | Quits at once. The session keeps the unsaved text for the next start (§4.22). |
| Quit with dirty files, hot exit off | `UNSAVED` · `Save changes to {n} files?` · file list · `Cancel` · `Don't save` · `Save all` | The window close is held with `CancelClose`. |
| Hot exit can't write the session | The quit sheet, with `Couldn't save: unsaved edits can't be kept for next time ({os error})` | The close is held, as with hot exit off. |
| Folder open in another AtomaCode window | `{folder} is open in another AtomaCode window, so this one won't keep unsaved edits for next time.` (status, info; and an Output warn row) | Once, as the folder opens. Quitting with dirty files then opens the quit sheet, as with hot exit off (§4.22). |
| Settings or keymap problem | Row `{file}:{line}: {message}` in the AtomaCode Output channel; for an error, status `{file} has a problem. See Output › AtomaCode.` | Error or warning row; the location opens the file at that line (§4.22). Also written to the log file. |
| Workspace section that runs programs, folder not trusted | Output warning `{file}:{line}: [{section}] runs programs, so it is ignored until you trust this folder (command palette: Trust this folder)` | The section is ignored. |
| Chord started | Status: `{keys} pressed. Waiting for the next key.` | 3 s. |
| Chord not matched | Status: `{keys} then that key is not a shortcut` | Error colour, 4 s. The key is swallowed. |
| Save failure during quit | `Couldn't save: {os error}` after the file's name | The sheet stays open. |
| Link: waiting | Chip `Waiting for rustudio`. Tooltip `Listening on 127.0.0.1:{port}. Start rustudio and open this project.` | Static dotted-ring glyph. Header `OFFLINE` + `rustudio not connected`. |
| Link: connected | Chip `rustudio · {project}`. Tooltip `Connected to rustudio. Project: {project}.` | One beam lap. Header `LIVE` + `{project}`. Live edge on. Separator row `RUSTUDIO CONNECTED · {PROJECT} · {hh:mm:ss}`. |
| Link: project mismatch | Chip `Project mismatch · {other}`. Tooltip `rustudio has "{other}" open, but this folder is "{folder}". Open the matching folder (Ctrl+O) or switch projects in rustudio.` | No beam. The same chip appears in the Output header. Lines still show; links resolve only to files in this folder. |
| Link: port busy | Chip `Port {port} busy · Retry`. Tooltip `Another program is using port {port}, so rustudio can't connect. Close that program, then click to retry.` | Click, Enter or Space retries. If still busy, the status bar shows `Port {port} is still busy.` for 4 s. |
| Link: connection lost | Separator row `RUSTUDIO DISCONNECTED · {hh:mm:ss}` | The chip crossfades to Waiting. The live edge turns off. Existing lines stay. |
| Output: waiting, no lines | Pill `Waiting for rustudio`; caption `Output streams here once rustudio connects.` | The orb turns once, then holds still. |
| Output: connected, no lines | `Connected to {project}` · `Output appears here when scripts run.` | 6px mint dot instead of the orb. |
| Output: port busy, no lines | `rustudio can't connect` · `Port {port} is already in use by another program.` | 6px error dot. |
| Output: mismatch, no lines | `rustudio has {other} open` · `Lines from it still show here. Links open only files in this folder.` | 6px amber dot. |
| Output: streaming | — | Rows stick to the bottom. Counts update as lines arrive. |
| Output: scrolled up while lines arrive | Chip `{n} new lines` | Following stops. A click on the chip or End resumes it. |
| Output: cap reached | `OLDER LINES REMOVED · KEEPS THE LAST 10,000` | Pinned first row. |
| Error row hover (resolvable) | Tooltip `Open {path}:{line}` | Span underlined, PointingHand cursor. |
| Error row clicked, or F8 (resolvable) | — | The file opens or its tab activates, and focus moves to the editor. The caret goes to line:col (column 1 if none). The line is centred with an instant scroll. It gets a static jump band, an error-coloured line number and a gutter marker until the next edit in that buffer or the next jump. The row gets a mint bar. |
| Jump to a line past the end of the file | Status: `Line {n} is past the end of {name} ({m} lines). Jumped to the last line.` | Jumps to the last line with the same band. |
| Error row not resolvable | Tooltip `Not in this folder: {location}`. On click, status: `Not in this folder: {location}` | No underline, no pointer cursor. The status message is in error colour for 4 s. Nothing opens. |
| Side panel or Output hidden (Ctrl+B / Ctrl+J) | — | The panel is removed and the code view takes the space. F8 still works. |
| Window unfocused or minimised | — | One-shot animations jump to their end state. The loading orb freezes. Lines still update the data. |
| Fonts missing | — | Silent fallback down the chain. Logged once. |

---

## 6. Motion

**Policy.**
- Any repaint redraws the whole egui window, so budgets below are counted in full frames.
- An idle window requests zero repaints: rustudio waiting, rustudio connected and quiet, or a large file open with no input.
- Verify this in debug builds with a frame counter that logs the frames painted per 10 s.

| Trigger | Animation | Duration | Easing | Repaint policy |
|---|---|---|---|---|
| Files ⇄ Instances switched | Selected pill slides; leading edge leads by up to 6px, trailing edge catches up | 160 ms | cubic-out | About 10 frames, then none |
| rustudio connects | One beam lap around the link chip; dot fades from grey to mint | 900 ms (dot 160 ms) | cubic-out (head), linear (dot) | About 54 frames, once per connection. `request_repaint` only while t < 1. Skipped when the window is unfocused. |
| Link state changes (lost, mismatch, port busy) | Chip fill, border and dot colour crossfade | 160 ms | linear | About 10 frames |
| Save succeeds | Mint check replaces the dirty dot, holds, fades | 400 ms hold + 300 ms fade | linear | One `request_repaint_after(400 ms)` plus about 18 frames |
| Banner appears | Content opacity 0 → 1; slot height appears at once | 150 ms | cubic-out | About 9 frames. Dismissal: 1 frame. |
| New lines arrive while scrolled up | "New lines" chip fades in, and out on resume | 120 ms | linear | About 7 frames each way. Count updates use the repaints already caused by line arrivals. |
| Waiting entered with Output empty | Orb turns one revolution, then holds still | 1600 ms | cubic-out | About 96 frames once. Zero while waiting. |
| Folder or sourcemap load over 150 ms | 14px orb turns at 0.5 rev/s | While loading; stops at 8 s | linear | `request_repaint_after(33 ms)` (about 30 fps) only while the loading flag is set. Frozen after 8 s. Stops when loading ends. |
| Hover enters the hero "Open folder" pill | Metal ring gradient rotates 90° | 500 ms | cubic-in-out | About 30 frames per hover-enter |
| Unsaved-changes sheet opens | Sheet rises 16px and fades in; backdrop goes to 55% | 180 ms | cubic-out | About 11 frames. Closing is instant. |
| Output lines arrive | None | — | — | The reader thread calls `request_repaint_after(50 ms)`: at most about 20 frames per second, only while lines arrive |
| Error row clicked or F8 | None: instant scroll and a static band | 0 | — | 1 frame |
| Status message expires | None: the text disappears | 0 | — | One `request_repaint_after(3 s or 4 s)` |
| Hover on rows, tabs, chips, buttons | None: fill changes instantly | 0 | — | Pointer-driven frames only |
| Typing, caret, tree expand or collapse, tab open or close, scrolling, panel resize | None (caret blink off) | 0 | — | Input-driven frames only |

---

## 7. Keyboard shortcuts

Global shortcuts are consumed before the panels are drawn. egui ignores an extra Shift or Alt when it matches a shortcut; a binding on an arrow key matches its modifiers exactly (2026-11-19). The app shortcuts below are the defaults; `keymap.toml` can add, change or remove them (§4.22). Widget keys (tree, Output, banner, sheet, editor) are fixed.

| Keys | Action |
|---|---|
| Ctrl+Shift+P | Command palette (§4.20) |
| Ctrl+, | Open settings: the Settings window (§4.36) |
| Ctrl+P | **M2b.** Go to file (§4.24) |
| Ctrl+G | **M2b.** Go to line (§4.25) |
| Ctrl+Shift+F | **M2b.** Show the Search view and focus its query (§4.23) |
| Ctrl+Alt+B | **M5.** Open the agent window in front, with its composer focused; pressed again, in either window, close it (ADR 0022, §4.35) |
| Agent composer, focused | **M5.** Enter sends, Shift+Enter adds a line, and Esc stops a running turn or returns to the editor (§4.26) |
| Ctrl+Shift+M | **M6.** Show Problems (§4.27) |
| Ctrl+\` / Ctrl+Shift+\` | **M8.** Show the terminal / start a new one (§4.30) |
| Ctrl+Shift+G | **M9.** Show Source control (§4.31) |
| Ctrl+Space | **M6.** Show completions (§4.28) |
| F12 / Ctrl+Click, Shift+F12 | **M6.** Go to definition, find all references (§4.28) |
| Alt+Left / Alt+Right, mouse back / forward | Go back / Go forward to where a jump left from (§4.28, 2026-11-19). Ctrl+- / Ctrl+Shift+- on macOS. Matched exactly: Shift+Alt+Left / Right still select by word in the editor. Alt+Left no longer moves by word on Windows and Linux; Ctrl+Left does. |
| Ctrl+Shift+O / Ctrl+T | **M6.** Go to symbol in file / in folder (§4.28) |
| F2 | **M6.** Rename symbol (§4.28). With the Files tree focused: rename the file (§4.32). |
| Ctrl+. | **M6.** Show code actions (§4.28) |
| Shift+Alt+F | **M6.** Format document with StyLua (§4.28) |
| Shift+Alt+A | Toggle block comment on the selections (§4.29, 2026-11-16). The code view's own key, like Ctrl+/; `toggle_block_comment` in the Edit menu and the palette. |
| Completion list, code-action menu | **M6.** Up / Down move, Enter or Tab picks, Esc closes. Signature help: Alt+Up / Alt+Down switch signatures. |
| Ctrl+F / Ctrl+H | Find / find and replace (§4.21) |
| F3 / Shift+F3 | Next / previous find match |
| Ctrl+O | Open folder |
| Ctrl+N | **§4.32.** New file: the name field in the Files tree |
| Ctrl+Shift+S | **§4.32.** Save as |
| Files tree, focused | **§4.32.** F2 rename, Delete delete (asks first), Ctrl+X / C / V cut, copy, paste |
| Ctrl+S | Save the active file. Does nothing when clean. Retries after a failed save. |
| Ctrl+W | Close the active tab. Opens the unsaved-changes sheet if dirty. |
| Middle-click a tab | Close that tab (same rules as Ctrl+W) |
| Ctrl+Tab / Ctrl+Shift+Tab | **M7.** Most recently used tab, while Ctrl is held (§4.29) |
| Ctrl+PageDown / Ctrl+PageUp | Next / previous tab in the strip |
| Ctrl+Shift+[ / Ctrl+Shift+] | **M7.** Fold / unfold at the caret (§4.29) |
| Ctrl+B | Show or hide the side panel |
| Ctrl+J | Show or hide Output |
| Ctrl+Shift+E | Focus the side-panel tree, showing the panel if hidden. Pressed again: switch between Files and Instances. |
| Ctrl+Shift+U | Focus Output, showing it if hidden |
| Esc | From the tree, Output or a banner button: return focus to the editor. With nothing focused: focus the editor. The code view drops focus on Esc, as `TextEdit` did, so a second Esc returns to it. |
| F8 / Shift+F8 | Jump to the next / previous Output row with a resolvable location. Works with Output hidden. |
| Ctrl+= / Ctrl+- / Ctrl+0 | egui's built-in UI zoom |
| Tree, focused | Up / Down move. Left collapses or goes to the parent. Right expands or goes to the first child. Enter opens the file or script. Space toggles a folder. Home / End jump to the first / last row. |
| Segmented switch, focused | Left / Right switch tabs |
| Output, focused | Up / Down / PageUp / PageDown / Home scroll. End scrolls to the bottom and resumes following. |
| Banner visible on the active buffer | Alt+R: `Reload and discard`. Alt+K: `Keep mine`. Tab moves into the buttons; Enter or Space activates only the focused button. |
| Port-busy link chip, focused | Enter or Space retries the bind |
| Unsaved-changes sheet | Enter: Save / Save all. Alt+N: Don't save. Esc: Cancel. Tab cycles the buttons. |
| Editor | Ctrl+A / C / X / V / Z / Y, Ctrl+Left / Right, Home / End, Up / Down, PageUp / PageDown, Shift to select. Mouse: click, drag, double-click selects a word, triple-click a line. Tab indents, Shift+Tab outdents (ADR 0006). **M7:** Ctrl+/ comment, Shift+Alt+A block comment (2026-11-16), Alt+Up / Down move lines, Shift+Alt+Up / Down copy lines, Ctrl+Shift+K delete lines, Ctrl+L select line; Alt+Click, Shift+Alt+drag, Ctrl+Alt+Up / Down, Ctrl+D, Ctrl+Shift+L add carets, Esc drops them (§4.29). |

**Focus ring.** Every focusable custom widget shows a 1.5px mint ring at 70% alpha, offset 2px, when focused from the keyboard. No shortcut starts motion inside the code area.

---

## 8. Out of scope / later ideas

1. Output level filter and a Clear button.
2. Selecting and copying text from Output rows.
3. A custom title bar merged into the app chrome. It needs `with_decorations(false)` plus custom drag and resize handling.
4. An Atom syntax theme built from these tokens.
5. A "synced to rustudio" confirmation, once the link protocol gains an acknowledgement message.

---

### Verification notes

- **Contrast.** Ratios were computed with the WCAG formula. They have not been checked on a real display at 100% or 125% scaling.
- **egui API names.**
  - **egui 0.37 (roadmap M2a):** screenshots use `Context::request_screenshot` with a callback; ids use `Id::unique` (`Id::new` is deprecated); `Ui::id` is `Ui::scope_id`; scroll state reads `clamped_offset()`; `default_fonts` must be enabled explicitly.
  - Verified against egui 0.36.2 (vendored in rustudio) and eframe 0.36.2: `App::ui`, `Panel::left/bottom(..).show(ui, ..)`, `CentralPanel::show(ui, ..)`, `TextEdit::frame(Frame::NONE)`, the layouter signature, `TextEditState::load/store`, `CCursorRange::one(CCursor::new(..))`, `consume_shortcut`, `ScrollArea::vertical_scroll_offset`.
  - Since ADR 0006, the `TextEdit` names above matter only for single-line fields. The code view uses `ScrollArea::show_viewport`, `Painter`, `Event` and `PlatformOutput.ime`.
  - Still to check while coding: `Modal::area`, the focus-lock API for the code view, and whether `consume_key` for Alt+R / Alt+K also stops a text event.
- **Estimates and hypotheses.**
  - Estimates, not measured: the Consolas advance width and the title-bar heights. The line and column counts depend on them.
  - Hypothesis behind ADR 0006, to be measured by its benchmark gate: relaying out the whole galley on every keystroke may lag above about 20k lines.
- **Dependencies on other decisions.**
  - The folder picker uses `rfd`, approved in the plan.
  - Location parsing and the mismatch rule follow the rustudio link protocol v1 (`docs/RUSTUDIO_LINK.md`): one-way, `hello` and `log` messages, with locations parsed from `Full.Name:line:` text.