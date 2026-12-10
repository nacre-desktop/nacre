# Nacre reveal CPU references

These are the current Nacre CPU-rendered frames for the dashboard, launcher,
and control-centre openings. The route smoke test compares each frame byte for
byte with `TreeCpuRenderer` output and exports the same set when
`NACRE_REVEAL_REFERENCE_DIR` is set.

Each route has samples at elapsed progress 0, 0.25, 0.5, 0.75, and 1 at scales 1 and
1.5. PNG files contain the full layer-surface buffer canvas (origin 0,0) as
premultiplied RGBA8 channel bytes. Each per-frame JSON also records scene bounds,
scene offset, the layer surface's output-global origin, contour crop coordinates,
elapsed sample time, and eased progress. These are not screenshots from a live
compositor.

Every panel grows out of the frame and draws its own join (S3, U1; Bead B0499):
no frame art, so no compositor plan or atlas, and the JSON names no plan (`crop`
is the scene bounds). Each slides out of its joined edge at its full span there
with no trigger: only its depth grows, and its content slides with the growing
edge (`slide_distance` is the body's depth). Its fillets keep their offset from
the body side they sit at, so the control centre's leading ones ride the growing
edge (Bead B0506), and content not yet slid out stays behind the joined edge,
off the bar (Bead B0507).

The route smoke pins text rendering to Bead's `bead-test/fonts/IBMPlexSans.ttf`
and `FixtureSymbols.ttf`, mapping Symbols families to `Bead Test Symbols` and
other text to `IBM Plex Sans`. This keeps the CPU references independent of the
build host's Fontconfig choices, including the asynchronous worker preparation
used by the compositor planner.
