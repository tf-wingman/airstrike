# Interface themes

Provide exactly six named choices. Show the actual colors in the selector. Apply the selected theme to navigation, the work area, tables, editors, charts, reports, overlays and the Coordinator. Preserve the selection between sessions.

Use the published sRGB colors below. The choice of which swatch serves each AirStrike control is a product decision. Keep the same layout, hierarchy and status meanings in all themes.

## Surfaces and text

| Theme | Canvas | Panel | Canvas text | Panel text | Selected row | Selected text |
| --- | --- | --- | --- | --- | --- | --- |
| Material Light | `#FEF7FF` | `#F3EDF7` | `#1D1B20` | `#1D1B20` | `#EADDFF` | `#21005D` |
| Material Dark | `#141218` | `#211F26` | `#E6E0E9` | `#E6E0E9` | `#4F378B` | `#EADDFF` |
| Monokai Light | `#FAFAFA` | `#E6E3C3` | `#49483E` | `#49483E` | `#CCC9AD` | `#49483E` |
| Monokai Dark | `#272822` | `#1E1F1C` | `#F8F8F2` | `#F8F8F2` | `#414339` | `#F8F8F2` |
| Solarized Light | `#FDF6E3` | `#EEE8D5` | `#586E75` | `#073642` | `#073642` | `#FDF6E3` |
| Solarized Dark | `#002B36` | `#073642` | `#839496` | `#93A1A1` | `#93A1A1` | `#002B36` |

Use the canvas for the main work area. Use the panel for navigation, the Coordinator and grouped details. Pair each surface with its specified text. Keep selected rows legible when focus moves into chat.

## Controls and results

| Theme | Primary fill | Button text | Pass icon | Fail icon |
| --- | --- | --- | --- | --- |
| Material Light | `#6750A4` | `#FFFFFF` | `#625B71` | `#B3261E` |
| Material Dark | `#D0BCFF` | `#381E72` | `#CCC2DC` | `#F2B8B5` |
| Monokai Light | `#684D99` | `#FAFAFA` | `#0089B3` | `#F9005A` |
| Monokai Dark | `#66D9EF` | `#272822` | `#A6E22E` | `#F92672` |
| Solarized Light | `#073642` | `#FDF6E3` | `#6C71C4` | `#DC322F` |
| Solarized Dark | `#93A1A1` | `#002B36` | `#859900` | `#93A1A1` |

- Use primary fill for the main action and for the keyboard focus ring on the canvas and panels. Leave a visible gap around a focused filled control. On a selected row, use the selected text color for the focus ring.
- Use a check mark and a cross with explicit status text. Use normal surface text for labels. On selected rows, use selected text for icons and labels. Keep skipped, blocked, incomplete and unverified results distinct by shape and text.
- Underline links. Use readable labels for series, axes and values. Use a marker or line pattern as well as color for charts. Do not communicate state by color alone.
- Preserve the named palette. Avoid automatic inversion, opacity on text and global color filters. Use spacing and weight to show hierarchy. Reserve saturated colors for small areas that need attention.

## Verification

1. Compare computed sRGB values with both tables for each theme. Check hover, selection, keyboard focus and error states in the suite table, a case, a report and the chat panel.
2. Require at least 4.5 to 1 contrast for normal text and 3 to 1 for essential icons, focus indicators and control boundaries against adjacent surfaces. Check actual pairs without rounding the result.
3. Verify that changing themes preserves edits, scroll position, selected case and chat context.

The listed button pairs have at least 5.6 to 1 contrast. The pass and fail icons have at least 3 to 1 on both unselected surfaces. Solarized uses stronger text colors on the panels. Solarized Dark uses a high-contrast cross for failure because the palette red is too faint on that panel.

## Color sources

**Material Light and Dark.** Use the Material 3 Web v0.192 reference palette and role definitions.

- https://raw.githubusercontent.com/material-components/material-web/main/tokens/versions/v0_192/_md-ref-palette.scss
- https://raw.githubusercontent.com/material-components/material-web/main/tokens/versions/v0_192/_md-sys-color.scss

**Monokai Light.** Use zoxon's Monokai Light. Keep its MIT notice with redistributed theme material.

- https://raw.githubusercontent.com/zoxon/vscode-theme-monokai-light/master/themes/Monokai%20Light%20Theme-color-theme.json
- https://raw.githubusercontent.com/zoxon/vscode-theme-monokai-light/master/LICENSE.md

**Monokai Dark.** Use the classic VS Code Monokai palette.

- https://github.com/microsoft/vscode/blob/main/extensions/theme-monokai/themes/monokai-color-theme.json

**Solarized Light and Dark.** Use Ethan Schoonover's original sRGB palette.

- https://ethanschoonover.com/solarized/

**Contrast checks**

- https://www.w3.org/WAI/WCAG22/Understanding/contrast-minimum.html
- https://www.w3.org/WAI/WCAG22/Understanding/non-text-contrast.html
