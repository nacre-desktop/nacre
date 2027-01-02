# N0457: The folded shell and its family

Status: done 2027-01-02. The owner picked one icon family for all five projects: shapes folded like thin sheets, each
with a lit and a shaded side. Only Nacre has the pearl. It replaces the refined mark of [N0315](0315-logo-swap.md) and
the files of [N0413](0413-branding-assets.md).

| Project | Icon |
| --- | --- |
| Nacre | the shell in four folded chambers, with a shaded pearl |
| Lamella | three curved sheets |
| Bead | a folded bead on a straight thread |
| Orient | an eight-pointed star with a white glint |
| Clasp | two halves that close around a keyhole |

## In the product

`nacre/shell-tools/branding/` holds the only sources:

- `nacre-master.svg`, the shell, and `nacre-app.svg`, the same shell with a shorter last chamber;
- `APP-big.svg.in` and `APP-small.svg.in`, one symbol per app, placed right under the shell's lip. The small one is
  plainer and stays readable at 16 px.

The artwork carries palette tokens instead of colours, in the grammar of Bead's themed images: `@a|b|t@` mixes two roles
and `@fold|a|b|t|light|shade@` paints one face. A face is lit toward white, or deepened in its own hue and pulled toward
a dark tone. A luminance ceiling, chosen by the surface, keeps the two sides of every fold apart, also on pale, grey and
light palettes. The same rule exists three times, each with the same expected values in its tests: Bead's
`bead-ui/src/themed.rs` for the shell, `crates/nacre-helper/src/branding.rs` for everything that is published, and
`nacre/login/LogoData.js` for the login theme. The Brain page mixes the same faces in CSS.

`branding.rs` publishes, per palette:

- `nacre*.svg` with the large symbols, `nacre*-compact.svg` with the small ones (also the hicolor app icons) and
  `nacre*-symbolic.svg` in one colour, where shaded faces are half as strong;
- `nacre*.png` at 512 px: app pictures, the lock screen's and the one Kitty shows;
- `nacre-text.ans`, the shell in 36 x 18 cells of quarter blocks with its own colours, `nacre-text.txt`, the same
  without colours (only the faces in the light and the pearl) and `nacre-ai-text.txt`, a 12 x 3 braille mark.

`python3 tools/generate_branding.py --build` copies the artwork to the shell's themed images, the login theme and the
Brain page; `--check` runs in the tests. The bar, the dashboard and Welcome link to the copy in `shell/ui`.

## In the repositories

`assets/branding/` has, for each project, `NAME-dark.svg` (for dark pages), `NAME-light.svg` (deeper colours for white
pages), `NAME-mono.svg` and `NAME-social-preview.png`, and for Nacre also avatars and logos with the name, set in IBM Plex
Sans and drawn as paths. Every README starts with its icon at 180 px, the name, one line about it and its links, and has
the same family row. The organisation's avatar and the social previews are set by hand on GitHub.

The bar's top left has even gaps: 16 to 17 px from the edge to the shell, to the stack name and to the first pearl.
