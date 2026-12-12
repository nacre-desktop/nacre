"""Bead ends a node's child list at the first nil, so `cond and X or nil,` must come last."""

from pathlib import Path
import re
import unittest

ROOT = Path(__file__).resolve().parents[2]
KEYED = re.compile(r"\s*(?:[A-Za-z_]\w*\s*=(?!=)|\[)")


def holes(source):
    """Yield (line, element) for a positional `... or nil` followed by another positional element."""
    stack, i, line = [], 0, 1  # stack: [bracket, element start, its line, finished elements]
    while i < len(source):
        c = source[i]
        if source.startswith("--", i):
            i = source.find("\n", i) if source.find("\n", i) >= 0 else len(source)
            continue
        if c in "\"'":
            j = i + 1
            while source[j] != c:
                j += 2 if source[j] == "\\" else 1
            i = j + 1
            continue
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
                    (n, t, re.sub(r"--[^\n]*", "", t).strip())
                    for n, t in parts
                    if re.sub(r"--[^\n]*", "", t).strip()
                ]
                for k, (n, raw, text) in enumerate(items):
                    if (
                        "nil-ok" not in raw
                        and not KEYED.match(text)
                        and re.search(r"\bor\s+nil$", text)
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

    def test_shell_has_no_nil_before_a_later_child(self):
        found = [
            f"{path.relative_to(ROOT)}:{n}: {text}"
            for path in sorted((ROOT / "shell").rglob("*.luau"))
            for n, text in holes(path.read_text())
        ]
        self.assertEqual(found, [])


if __name__ == "__main__":
    unittest.main()
