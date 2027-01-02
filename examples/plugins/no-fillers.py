#!/usr/bin/env python3
"""Leaves out words like "um" and "uh": "Um, I think, uh, yes." becomes
"I think yes."
"""

import os
import re
import sys

FILLERS = {
    "en": ["um", "umm", "uh", "uhm"],
    "de": ["äh", "ähm", "öh", "öhm"],
}
# What fills a gap in one language can be a real word in another.
REAL_WORDS = {"de": ["um"]}

# "de en" for someone who speaks German and English.
languages = os.environ.get("YAPPR_LANGUAGES", "").split() or list(FILLERS)
fillers = {word for language in languages for word in FILLERS.get(language, [])}
fillers -= {word for language in languages for word in REAL_WORDS.get(language, [])}


def leave_out(found):
    before, words, after = found.groups()
    after = after or ""
    if words[0].isupper():
        # It began a sentence, so the next word does now.
        after = after.upper()
    return after if before else after.lstrip()


text = sys.stdin.read()
changed = text
if fillers:
    word = "(?:" + "|".join(sorted(fillers, key=len, reverse=True)) + r")\b"
    pattern = rf"(^|[,\s]+)\b({word}(?:[,…]*\s+{word})*)[,…]*(\s+\w)?"
    changed = re.sub(pattern, leave_out, text, flags=re.IGNORECASE)

# Printing nothing would count as a failure.
sys.stdout.write(changed if changed.strip(" .,…") else text)
