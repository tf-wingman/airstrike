# Interface themes

Provide exactly six named choices. Show the actual colors in the selector. Apply the selected theme to navigation, the work area, tables, editors, charts, reports, overlays and the Coordinator. Preserve the selection between sessions.

Use the sRGB values below. Keep the same layout, hierarchy and status meanings in all themes.

## Surfaces and text

| Theme | Canvas | Panel | Canvas text | Panel text | Selected row | Selected text |
| --- | --- | --- | --- | --- | --- | --- |
| Material Light | `#FFFFFF` | `#F5F5F5` | `#212121` | `#212121` | `#E3F2FD` | `#0D47A1` |
| Material Dark | `#121212` | `#212121` | `#FAFAFA` | `#FAFAFA` | `#0D47A1` | `#E3F2FD` |
| Monokai Light | `#FAFAFA` | `#F4F3EC` | `#49483E` | `#49483E` | `#CCC9AD` | `#49483E` |
| Monokai Dark | `#272822` | `#1E1F1C` | `#F8F8F2` | `#F8F8F2` | `#414339` | `#F8F8F2` |
| Solarized Light | `#FDF6E3` | `#EEE8D5` | `#586E75` | `#073642` | `#073642` | `#FDF6E3` |
| Solarized Dark | `#002B36` | `#073642` | `#839496` | `#93A1A1` | `#93A1A1` | `#002B36` |

Use the canvas for the main work area. Use the panel for navigation, the Coordinator and grouped details. Pair each surface with its specified text. Keep selected rows legible when focus moves into chat.

## Controls and results

| Theme | Primary fill | Button text | Pass icon | Fail icon |
| --- | --- | --- | --- | --- |
| Material Light | `#1565C0` | `#FFFFFF` | `#2E7D32` | `#C62828` |
| Material Dark | `#90CAF9` | `#121212` | `#81C784` | `#EF9A9A` |
| Monokai Light | `#456A00` | `#FAFAFA` | `#558100` | `#F9005A` |
| Monokai Dark | `#A6E22E` | `#272822` | `#A6E22E` | `#F92672` |
| Solarized Light | `#116399` | `#FDF6E3` | `#596600` | `#DC322F` |
| Solarized Dark | `#52AFF0` | `#002B36` | `#859900` | `#F15C57` |

- Use primary fill for the main action and for the keyboard focus ring on the canvas and panels. Leave a visible gap around a focused filled control. On a selected row, use the selected text color for the focus ring.
- Use a check mark and a cross with explicit status text. Use normal surface text for labels. On selected rows, use selected text for icons and labels. Keep skipped, blocked, incomplete and unverified results distinct by shape and text.
- Underline links. Use readable labels for series, axes and values. Use a marker or line pattern as well as color for charts. Do not communicate state by color alone.
- Preserve the named palette. Avoid automatic inversion, opacity on text and global color filters. Use spacing and weight to show hierarchy. Reserve saturated colors for small areas that need attention.

## Syntax colors in the interface

Use the role of each field to select its color. Leave descriptions, instructions and raw logs in the normal text color. Use the selected text color inside a selection. Material uses standard web controls and neutral labels.

In JSON values, use the keyword color for field names. Distinguish quoted strings from numbers. Use the constant color for true, false and null. Keep missing values neutral. Preserve all quotes, digits and whitespace when the user copies a value.

| Syntax role | AirStrike use | Monokai Light | Monokai Dark | Solarized Light | Solarized Dark |
| --- | --- | --- | --- | --- | --- |
| Large keyword | Page heading, brand mark | `#F9005A` | `#F92672` | `#CB4B16` | `#D45520` |
| Keyword | Active tab, column heading, field name | `#C30046` | `#FF5A94` | `#A73D12` | `#FF7D44` |
| String | Product name, runner, path, revision ID | `#6E671F` | `#E6DB74` | `#17665F` | `#36B7AD` |
| Function | Workflow action, link, primary control | `#456A00` | `#A6E22E` | `#116399` | `#52AFF0` |
| Type | Section, method, category | `#006A8A` | `#66D9EF` | `#596600` | `#9BB500` |
| Parameter | Input label | `#904D00` | `#FD971F` | `#50559A` | `#A2A5F4` |
| Number | Counts and revision numbers | `#684D99` | `#AE81FF` | `#AB2268` | `#FF68AD` |
| Constant | Run, stage and review states | `#684D99` | `#AE81FF` | `#795B00` | `#D1A118` |

Use the original Monokai pink for large headings. Adjust its lightness for small text. Monokai Light uses a pale panel and deeper text colors to keep the same roles visible on a light background.

## Verification

1. Compare computed sRGB values with the tables for each theme. Check hover, selection, keyboard focus and error states in the suite table, a case, a report and the chat panel.
2. Require at least 4.5 to 1 contrast for normal text and 3 to 1 for essential icons, focus indicators and control boundaries against adjacent surfaces. Check actual pairs without rounding the result.
3. Verify that changing themes preserves edits, scroll position, selected case and chat context.

The listed button pairs have at least 5.6 to 1 contrast. The pass and fail icons have at least 3 to 1 on both unselected surfaces.

## Color sources

**Material Light and Dark.** Use neutral surfaces and Material blue for actions, links and selection. Use Blue 800 on light surfaces and Blue 200 on dark surfaces. Both keep small links readable on panels.

- https://mui.com/material-ui/customization/color/
- https://mui.com/material-ui/customization/dark-mode/

**Monokai Light.** Use zoxon's Monokai Light. Keep its MIT notice with redistributed theme material.

- https://raw.githubusercontent.com/zoxon/vscode-theme-monokai-light/master/themes/Monokai%20Light%20Theme-color-theme.json
- https://raw.githubusercontent.com/zoxon/vscode-theme-monokai-light/master/LICENSE.md

**Monokai Dark.** Use the original Monokai syntax roles and the classic VS Code Monokai surfaces.

- https://monokai.pro/history
- https://github.com/microsoft/vscode/blob/main/extensions/theme-monokai/themes/monokai-color-theme.json

**Solarized Light and Dark.** Use Ethan Schoonover's original surfaces. Map the orange used for Python imports to field names. Adjust the accent lightness for readable text on both surfaces. Reserve red for errors.

- https://ethanschoonover.com/solarized/
- https://github.com/microsoft/vscode/blob/main/extensions/theme-solarized-dark/themes/solarized-dark-color-theme.json

**Contrast checks**

- https://www.w3.org/WAI/WCAG22/Understanding/contrast-minimum.html
- https://www.w3.org/WAI/WCAG22/Understanding/non-text-contrast.html
