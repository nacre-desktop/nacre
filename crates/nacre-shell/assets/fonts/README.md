Commissioner, SIL OFL 1.1 (Commissioner-OFL.txt), version 1.001. The name Commissioner is not a Reserved Font Name.
Source: https://github.com/google/fonts/tree/main/ofl/commissioner (Commissioner[FLAR,VOLM,slnt,wght].ttf, sha256 db01279a6eb8676ee62675a4d7e5edbfe5f08fbc109358e2f49760b70c0447d3).
Both files are fonttools instances (varLib.instancer) of that variable font with slnt pinned to 0 and wght kept variable (100-900):
- Commissioner.ttf: FLAR 0, VOLM 0, family "Commissioner" (the interface face).
- Commissioner-Display.ttf: FLAR 100, VOLM 100, family "Commissioner Display" (name table renamed; for display sizes).
Both then have their vertical metrics changed (hhea and OS/2 typo ascender 2034 -> 1976, descender -412 -> -470; the line height stays 2446), so capitals and digits (1426 tall) are drawn in the middle of a line. As published they sit 0.049 em low, which put every label below the centre of its button. `crates/nacre-shell/assets/fonts/centre-metrics.py` makes that change.
The shell writes them to $XDG_CACHE_HOME/nacre/fonts/ (~/.cache/nacre/fonts/, removed on uninstall) when missing and registers them with Fontconfig for its own process only.
