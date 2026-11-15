# ADR 0008: Layout v2: side views, bottom tabs and the agent panel

- Status: **accepted**. The owner decided on 2026-11-12: the icon switch, the agent panel on a right dock, Replace all writing files that aren't open directly (after a confirm sheet), and views hidden until their milestone ships.
  - **Amended 2026-11-15 by ADR 0022:** the right dock of decision 1 is gone. The agents have a window of their own; the bottom panel now spans from the side panel to the window's right edge, and the session keeps that window's size in place of the dock's width.
- Date: 2026-11-12
- Decided by: project owner
- Context: roadmap M2b asks for a layout spec before any code. The window today has room for two side tabs (Files, Instances) and one bottom panel (Output). The v1 roadmap adds:
  - side views: Search (M2b), Source control (M9);
  - bottom panels: Problems (M6), Terminal (M8), Debug (M12, only if spike S3's condition is met);
  - an Agent panel for the harness (M5).
- The detailed visuals are in `docs/ATOMACODE_DESIGN.md`: §2 (Layout v2), §4.5, §4.13, §4.21 and §4.23–§4.25, all marked M2b.

## Decision

1. **Three docks around the code: left, bottom and right.**
   - **Left:** the side panel, as today: 248px default, 180–420px, Ctrl+B.
   - **Right:** the Agent panel. It runs full height, like the side panel. Default 400px, 320–720px. Ctrl+Alt+B shows or hides it, and it is hidden until M5 ships it.
   - **Bottom:** spans only the editor column, between the left and right docks. 180px default. Ctrl+J shows or hides it.
   - **Panel order:** status bar, side panel, agent panel, bottom panel, central panel. The status bar stays full width.
2. **The side panel switches views with an icon segmented switch** in its existing 36px header.
   - Each segment is a painted 14px glyph with a tooltip: `Files (Ctrl+Shift+E)`, `Instances`, `Search (Ctrl+Shift+F)`, and later `Source control (Ctrl+Shift+G)`.
   - The view's name moves to the label row under the switch, as a micro label.
   - `paint::segmented` grows from 2 segments to N.
3. **The bottom panel gets tabs in its 28px header:** `OUTPUT`, `PROBLEMS`, `TERMINAL`, `DEBUG`, as micro labels.
   - The selected tab is text.primary, with a 2px mint underline.
   - Each tab owns the rest of the header: Output keeps its state tag, subtitle and counts.
4. **A view or tab appears only when its milestone ships.** M2b shows Files, Instances and Search, and only the Output tab. There are no empty placeholders. The code reserves the slots, so later milestones add an enum variant and a draw function.
5. **The session remembers the layout:** the side view, the bottom tab, each panel's visibility, and the three panel sizes. Sizes are new; today they reset on every start.

## Consequences

- Files | Instances loses its text labels: icons and tooltips replace them. That changes the approved §4.5 look.
- Ctrl+J now toggles the bottom panel, not only Output; Ctrl+Shift+U still focuses Output.
- At 1366x768 with both docks open, the code view is about 718px wide, about 86 columns (estimate, same font metrics as §2). The agent panel starts hidden, so the default stays as today.
- Command ids added in M2b: `show_search` (Ctrl+Shift+F, which also focuses the query), `go_to_file` and `go_to_line`. `toggle_agent_panel` comes with M5.

## Alternatives considered

- **An activity bar** (a 40px icon column at the far left, as in VS Code). It scales to many views, and clicking the active icon collapses the panel. But it costs 40px of every layout for at most four views, and it is a new component. Kept as the fallback if the icon switch reads poorly.
- **Text segments.** "Files | Instances | Search" fits at 248px, but four segments with "Source control" do not fit below about 300px. That would force the switch to change again in M9.
- **The agent panel as a bottom tab, or as an editor tab.** A transcript needs height, and a bottom tab would compete with Output and Terminal. An editor tab hides the code the agent is editing. Zed and VS Code both put agent chat on a right dock.
- **Placeholders for unbuilt views.** These show the roadmap, but every empty view is a dead click until its milestone ships.
