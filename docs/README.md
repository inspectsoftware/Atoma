# Atoma docs

What each document is for, and who it is written for.

## For people using Atoma Code

Both pages are also built into the app: **Help › Getting started** and **Help › User guide**.

| Doc | What |
|---|---|
| [GETTING_STARTED.md](GETTING_STARTED.md) | The first things to do: open a folder, the trust question, run code, find help |
| [USER_GUIDE.md](USER_GUIDE.md) | Everything else: settings, extensions, languages, git, run and build, tests, debugging, tasks, agents, keys, where files are kept |

## Design and plans

| Doc | What |
|---|---|
| [MASTERPLAN.md](MASTERPLAN.md) | The long plan for the whole project: the Atom language, its compiler, VM and runtime, and Atoma Code |
| [VISION.md](VISION.md) | What the Atom language is for, and the claims it still has to prove |
| [LANGUAGE_SPEC.md](LANGUAGE_SPEC.md) | The Atom language specification, 0.1 draft. Atom has no compiler yet |
| [ATOMACODE_DESIGN.md](ATOMACODE_DESIGN.md) | Atoma Code's UI design spec: layout, design tokens, and each component |
| [ARCHITECTURE.md](ARCHITECTURE.md) | The repository, Atoma Code's core modules, its threads and trust boundaries |
| [ROADMAP.md](ROADMAP.md) | The milestones to Atoma Code v1 |

## Project records

These are working records, written as the project went. They quote decisions with their dates and keep the reasoning behind them. "The owner" in them means the project's maintainer.

| Doc | What |
|---|---|
| [decisions/](decisions/) | Architecture decision records (ADRs), one per significant decision, numbered in order |
| [research/](research/) | Research notes, experiments and spikes that the ADRs rest on |
| [STATUS.md](STATUS.md) | A dated log of what is built and what is not |
| [KNOWN_ISSUES.md](KNOWN_ISSUES.md) | Confirmed problems, where they are in the code, and when they would be worth fixing |
| [RELEASE_CHECKLIST.md](RELEASE_CHECKLIST.md) | The manual steps left before v1: CI, signing, and checks by hand |
| [RUSTUDIO_LINK.md](RUSTUDIO_LINK.md) | The protocol rustudio uses to send its Output to Atoma Code over a loopback socket |

Some research notes and ADRs cite the source of rustudio, a project by the same author, and Claude Code+, the author's fork of Synara. Neither is public, so those references can't be followed from here.
