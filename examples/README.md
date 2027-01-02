# Examples

Each folder holds the two files a person or agent writes: the parts list and the program. Everything else is made by `makey make`.

| Example | Idea | Needs soldering |
| --- | --- | --- |
| [window-minder](window-minder/firmware/src/app.cpp) | Tells me when to open a window | No |
| [stand-up](stand-up/firmware/src/app.cpp) | Notices I have been sitting for ages and nudges me, without being annoying | No |
| [night-glow](night-glow/firmware/src/app.cpp) | A lamp that wakes up softly when someone walks by at night | Yes, with a small circuit board |
| [is-it-up](is-it-up/software/app.py) | Raspberry Pi Zero 2 W. Watches your website and things at home, glows red and beeps when one stops answering | Yes |
| [radio-ring](radio-ring/firmware/src/ring.h) | Twelve small radios that let [SeeFi](https://github.com/pueo-labs/SeeFi) show where someone is standing, without a camera | No |

```bash
cp -r examples/stand-up ~/stand-up
makey --project-root ~/stand-up make
```

`scripts/check-examples.sh <makey binary>` builds all of them and fails unless every check passes. Stand Up was written by an AI agent given one sentence and the [Makey skill](../skills/makey/SKILL.md), then tidied. None has been built for real yet.

`scripts/check-ring.sh <seefi binary>` tests the Radio Ring further. Twelve simulated boards with clocks that disagree take turns on one channel, and the real SeeFi program must find a make-believe person in what they print. That proves the turn-taking and the data format. It says nothing about how radio behaves in your walls.
