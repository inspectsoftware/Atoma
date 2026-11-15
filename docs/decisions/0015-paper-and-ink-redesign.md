# ADR 0015: The paper-and-ink redesign

- Status: **accepted**. The owner chose design A ("Workbench sheet", made less cartoonish) from the redesign prototype on 2026-11-14, asked for it in the app, and chose "follow the OS" for light and dark.
- Date: 2026-11-14
- Decided by: project owner
- Evidence: the owner's "DS-OS" poster reference; the throwaway prototype `ide/atomacode/prototype-redesign.html` (three variants, A chosen); ADR 0008 (layout v2, unchanged by this ADR).

## Context

- The v1 look (docs/ATOMACODE_DESIGN.md §1, "Mint Hairline") is a near-black workbench with mint accents and pill shapes, taken from two reference videos.
- The owner replaced it with a printed-document world: frosted paper and ink, a monospace uppercase label voice, square corners, hairline rules, one blackletter wordmark, and a chrome logo (STATUS, 2026-11-14).
- The owner wants it to follow the OS's light or dark mode, with a setting to force either.
- Every colour was a `const` in `theme.rs`, so the palette could not change at run time.

## Decision

1. **Two prints of one palette:** Paper (light) and Negative (dark). The token names stay the same, except that `MINT*` becomes `ACCENT*` and `WINE` becomes `ERROR_LINE`. The values are in `theme.rs`.
   - **Paper:** ink `#141418` on paper `#ECECE8`, the code sheet `#F5F5F2`, rules `#D3D3D8` and `#B4B5BE`.
   - **Negative:** `#E7E7E2` on `#111114`, the code sheet `#0C0C0E`.
   - **One spot colour:** indigo `#3A40C4` (Negative: `#A3A8FF`) for the caret, focus, live and selected states. Errors and warnings keep their own red and amber.
   - **The primary button is an ink fill.**
   - Each text and background pair meets WCAG AA (4.5:1). The ratios were computed from the hex values, not measured on a build.
2. **Tokens are functions** (`theme::TEXT_PRIMARY()`) that read one process-wide flag.
3. **The print is chosen at start, and again whenever its setting, the OS's theme (with `system`) or a colour theme of the other kind asks for the other one** (amended 2026-11-15, the owner's word to build the "not built"). `theme::choose` installs the style and fonts again and gives the egui context a new generation; Markdown, Output and Search, which keep layouts with colours in them, lay out again when they see it. The code view lays its lines out each frame and needs nothing. Until then the print was never switched live.
   - The choice comes from `[editor] theme = "system" | "light" | "dark"` in the user settings file. `system` is the default, and it falls back to Paper when the OS doesn't report a theme.
   - eframe reports the OS theme only with the first frame. So `main.rs` sets the print on the first frame and builds the app on the second, once the new fonts are in.
   - **Why not live:** the Output, Markdown, Search and code-view caches bake colours into their layouts. A switch mid-run would leave them in the old print.
- A changed setting or OS theme applies at once (since 2026-11-15).
4. **The fonts are bundled** in the binary under the SIL OFL 1.1, with their notices in `installer/third-party`. They add about 630 KB.
   - Geist Regular and SemiBold for the interface, and Geist Mono for code.
   - Martian Mono Narrow Medium for the uppercase micro labels.
   - Grenze Gotisch Bold, cut from the variable font at weight 700, for the wordmark only.
   - The system faces (Segoe UI, Consolas, DejaVu) remain fallbacks, for the scripts Geist lacks.
5. **Shapes:** square corners everywhere except the radio dots. 1px hairline rules, and no glow or gradient decoration.
   - The window frame is cut on its top edge in the poster's folder-tab notch.
   - Bracketed micro labels such as `[EXPLORER]`.
   - Line icons drawn at a 1.2px stroke.
6. **Built in two steps:**
   - **R1:** the tokens, both prints, the fonts and the theme setting.
   - **R2:**
     - a 46px header band across the window: the mark, the Grenze wordmark, the frame's notched top edge, and a command field that opens the palette;
     - square buttons with uppercase Martian labels, plus square chips, cards and sheets;
     - square tabs: the active one opens into the code sheet under a 1px ink top line, accent while the editor has focus;
     - empty states with the chrome mark instead of the warm arcs.
   - The layout regions of ADR 0008 do not change, apart from the header band.
   - The view switch stays at the top of the side panel, square, with a registration mark on the selected cell. The prototype's separate side rail was not built.

## Consequences

- docs/ATOMACODE_DESIGN.md §3 now describes the old values. This ADR and `theme.rs` own the colours and fonts until that section is rewritten after R2.
- The terminal has a second 16-colour ANSI palette for Paper, with dark inks and a mid-grey "white".
- The installed binary grows by the fonts' size.
