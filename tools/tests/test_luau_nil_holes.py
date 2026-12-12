"""Bead ends a node's child list at the first nil, so `cond and X or nil,` must come last.

Flags a positional element ending in `or nil` (also `(c and X or nil)` and `if c then X else nil end`)
that is followed by another positional element of the same table. `-- nil-ok` in the element
marks a reviewed exception. Known limits: strings with `--` inside, `{` inside backtick
interpolations, and nil-able calls (`f()` that may return nil) are not seen.
"""

from pathlib import Path
import re
import unittest

ROOT = Path(__file__).resolve().parents[2]
KEYED = re.compile(r"\s*(?:[A-Za-z_]\w*\s*=(?!=)|\[)")
# A bare `... or nil` / `if .. else nil end`, or the same inside one pair of parentheses.
NILABLE = re.compile(
    r"\bor\s+nil$|\belse\s+nil\s+end$|^\(.*(\bor\s+nil|\belse\s+nil\s+end)\)$",
    re.S,
)
COMMENTS = re.compile(r"--\[\[.*?\]\]|--[^\n]*", re.S)


QUOTES = (
    ("--[[", "]]"),
    ("[[", "]]"),
    ("--", "\n"),
    ('"', '"'),
    ("'", "'"),
    ("`", "`"),
)


def skip(source, i):
    """The index after a comment or string starting at `i` (or `i` itself)."""
    for opener, closer in QUOTES:
        if source.startswith(opener, i):
            j = i + len(opener)
            while j < len(source) and not source.startswith(closer, j):
                j += 2 if source[j] == "\\" and closer in "\"'`" else 1
            return j + (0 if closer == "\n" else len(closer))
    return i


def holes(source):
    """Yield (line, element) for a nil-able positional element followed by another positional one."""
    # stack entries: [bracket, element start, its line, finished elements]
    stack, i, line = [], 0, 1
    while i < len(source):
        after = skip(source, i)
        if after != i:
            line += source.count("\n", i, after)
            i = after
            continue
        c = source[i]
        if c == "\n":
            line += 1
        if c in "({[":
            stack.append([c, i + 1, line, []])
        elif c in ")}]" and stack:
            kind, begin, first, parts = stack.pop()
            if kind == "{":
                parts.append((first, source[begin:i]))
                # (line, text with comments, text without) of each non-empty element
                items = [
                    (n, t, COMMENTS.sub("", t).strip())
                    for n, t in parts
                    if COMMENTS.sub("", t).strip()
                ]
                for k, (n, raw, text) in enumerate(items):
                    if (
                        "nil-ok" not in raw
                        and not KEYED.match(text)
                        and NILABLE.search(text)
                        and any(not KEYED.match(t) for _, _, t in items[k + 1 :])
                    ):
                        yield n, text.splitlines()[0][:80]
        elif c == "," and stack and stack[-1][0] == "{":
            kind, begin, first, parts = stack[-1]
            parts.append((first, source[begin:i]))
            stack[-1][1], stack[-1][2] = i + 1, line
        i += 1


class NilHoles(unittest.TestCase):
    maxDiff = None

    def test_detects_a_hole_and_accepts_a_trailing_nil(self):
        self.assertEqual(len(list(holes("x{a=1, c and y or nil,\n z}"))), 1)
        self.assertEqual(list(holes("x{z, a=1, c and y or nil}")), [])
        self.assertEqual(list(holes("x{c and y or nil, a=b or nil,}")), [])
        self.assertEqual(len(list(holes("x{c and y or nil, 'x,'..z}"))), 1)

    def test_detects_the_other_nil_forms(self):
        self.assertEqual(len(list(holes("x{(c and y or nil), z}"))), 1)
        self.assertEqual(len(list(holes("x{if c then y else nil end, z}"))), 1)
        self.assertEqual(list(holes("x{z, if c then y else nil end}")), [])
        self.assertEqual(list(holes("x{f(a, c and y or nil), z}")), [])

    def test_skips_comments_and_strings(self):
        self.assertEqual(list(holes("x{--[[ a or nil, b ]] z}")), [])
        self.assertEqual(list(holes("x{[[a or nil, b]], z}")), [])
        self.assertEqual(list(holes("x{`a or nil, b`}")), [])
        self.assertEqual(list(holes("x{-- nil-ok: paired\n c and y or nil, z}")), [])
        self.assertEqual(len(list(holes("x{--[[\n]] c and y or nil,\n z}"))), 1)

    def test_shell_has_no_nil_before_a_later_child(self):
        found = [
            f"{path.relative_to(ROOT)}:{n}: {text}"
            for path in sorted((ROOT / "shell").rglob("*.luau"))
            for n, text in holes(path.read_text())
        ]
        self.assertEqual(found, [])


if __name__ == "__main__":
    unittest.main()
