# Examples

Each folder holds the two files a person or agent writes: the parts list and the program. Everything else is made by `makey make`.

| Example | Idea | Needs soldering |
| --- | --- | --- |
| [window-minder](window-minder/firmware/src/app.cpp) | Tells me when to open a window | No |
| [stand-up](stand-up/firmware/src/app.cpp) | Notices I have been sitting for ages and nudges me, without being annoying | No |
| [night-glow](night-glow/firmware/src/app.cpp) | A lamp that wakes up softly when someone walks by at night | Yes, with a small circuit board |

```bash
cp -r examples/stand-up ~/stand-up
makey --project-root ~/stand-up make
```

`scripts/check-examples.sh <makey binary>` builds all three and fails unless every check passes. Stand Up was written by an AI agent given one sentence and the [Makey skill](../skills/makey/SKILL.md), then tidied. None has been built for real yet.
