# Bundled fonts

Subset webfonts actually shipped with the app (referenced by
`@font-face` in `src/styles/app.css`). The full source font packages
that used to live in `assets/fonts/` (75 MB) were removed once these
subsets were committed — the files here are canonical.

| File(s) | Family registered as | Source |
| --- | --- | --- |
| `inter-latin.woff2`, `inter-latin-italic.woff2` | `Inter` (variable, wght 100–900) | Google Fonts API (`css2?family=Inter:ital,opsz,wght@…`), latin subset |
| `geist-latin.woff2`, `geist-latin-italic.woff2` | `Geist` (variable, wght 100–900) | Subset locally (fonttools `pyftsubset`, latin + arrows/stars ranges, `kern,liga`) from `Geist-VariableFont_wght.ttf` / `Geist-Italic-VariableFont_wght.ttf` |
| `manrope-latin.woff2` | `Manrope` (variable, wght 200–800) | Subset locally (fonttools `pyftsubset`, same ranges/features) from `Manrope-VariableFont_wght.ttf` |
| `google-sans-{400,500,600,700}.woff2`, `google-sans-{400,700}-italic.woff2` | `Google Sans` (static weights) | Google Fonts API (`css2?family=Google+Sans:ital,wght@…`), latin subset |
| `roboto-latin.woff2` | `Roboto` (Roboto Flex variable, wght 100–1000) | Google Fonts API (`css2?family=Roboto+Flex:opsz,wght@…`), latin subset |
| `handwriting-latin.woff2` | `Handwriting` (Edu VIC WA NT Hand variable) | Google Fonts API (`css2?family=Edu+VIC+WA+NT+Hand:wght@400..700`), latin subset |
| `autography.otf` | `Autography` | Copied verbatim from the former `assets/fonts/autography/` (reserved for the future signature feature; not subsetted) |

To regenerate the woff2 subsets: request the css2 URLs above with a
modern Chrome user-agent (returns unicode-range-split woff2), keep the
blocks whose `unicode-range` starts with `U+0000-00FF` (latin), and
download those files under the names above. Non-Latin glyphs render
via per-glyph system font fallback.

Licenses (OFL-1.1 texts sit next to the fonts): `Inter-OFL.txt`,
`GoogleSans-OFL.txt`, `RobotoFlex-OFL.txt`,
`EduVICWANTHand-OFL.txt`, `Geist-OFL.txt`, `Manrope-OFL.txt`.
`autography.otf` has no license file in its
source folder — verify its terms before public redistribution.
