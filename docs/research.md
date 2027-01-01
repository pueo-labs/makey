# What others are doing

Surveyed 2027-01-01. Claims are the authors' own unless noted.

## Circuit boards

- [kicad-agent](https://github.com/santanu-p/kicad-agent) has the model state intent, while its server owns the KiCad file format and refuses to continue when a check fails. [SilkRoute](https://github.com/gchen19/SilkRoute-public) shows demos that reject bad boards.
- [kicad-mcp-pro](https://github.com/oaslananka/kicad-mcp-pro) ships a smaller default tool set because long tool lists get in an agent's way.
- Write-ups of agent-made boards ([focus.uy](https://focus.uy/post/agentic-pcb-design-what-we-learned-letting-claude-design-a-mixed-signal-schematic), [JLCPCB](https://jlcpcb.com/blog/claude-code-pcb-design)) agree that a board can pass its own checks and still have faults that an independent review catches.

**What Makey does about it:** the agent never writes KiCad files. KiCad checks the board and Makey reads it back. There are many good KiCad servers, so Makey does not compete on tool count.

## Cases and mechanical parts

- The author of a [build123d MCP server](https://experimentsin3d.substack.com/p/i-asked-claude-what-would-help-it) found that measuring and rendering tools helped a little on a CAD benchmark (0.639 against 0.627).
- [agentcad](https://agentcad.dev/) and [cad-agent](https://github.com/Svetlana-DAO-LLC/cad-agent) also give agents pictures of their models.

**What Makey does about it:** common cases are generated, not drawn by a model. A separate check measures the exported file, and agents can look at it.

## Firmware and hardware

- [pogo-pin](https://github.com/Majorwhiskey/pogo-pin) is built on commands that always finish, return JSON and use meaningful exit codes.
- [esp-idf-mcp](https://pypi.org/project/esp-idf-mcp/) exposes Espressif's build tools to agents.

**What Makey does about it:** every step has a time limit, and the program is run in Espressif's emulator before anyone touches hardware.

## Agents, skills and MCP

- The [skills specification](https://agentskills.io/specification) and [Anthropic's advice](https://platform.claude.com/docs/en/agents-and-tools/agent-skills/best-practices) favour a short main file with details one link away.
- [MCP 2026-07-28](https://claude.com/blog/bringing-mcp-2026-07-28-to-claude) makes the protocol stateless and adds interactive apps and long-running tasks. Viewers such as [mcp-app-stl-viewer](https://github.com/JoseAlcerreca/mcp-app-stl-viewer) show 3D models in chat and fall back to a picture.

**What Makey does about it:** a short skill, a Claude Code plugin, and pictures over MCP. The 2026-07-28 protocol is on the roadmap.

## The gap

Most projects cover one step: a board, a model or firmware. Few join them up, so that the same parts list drives the case, pins, code, board and shopping list. That is where Makey puts its effort.
