# Code signing policy

This policy takes effect once the project is accepted into the SignPath Foundation programme. Until then the installers are not code-signed.

Free code signing provided by [SignPath.io](https://about.signpath.io/), certificate by [SignPath Foundation](https://signpath.org/).

## What is signed

Only the Windows installer and the program inside it, built by the Release workflow in this repository (`.github/workflows/release.yml`) from a tag on the `main` branch. Nothing built on a personal computer is signed.

## Team roles

- Committers and reviewers: [michaelt604](https://github.com/michaelt604)
- Approvers: [michaelt604](https://github.com/michaelt604)

Changes from anyone else are reviewed by a committer before they are merged. Every signing request is approved by hand.

## Privacy

This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it.

The one network request the program makes on its own is the update check: when it starts it asks GitHub (`github.com`) whether a newer release exists, and downloads it if "Update automatically" is on in Settings. No information about you, your PC or your game is sent. Screen pictures and the game's log are read on your PC and never leave it.

## Uninstalling

Use "Add or remove programs" in Windows, or run `uninstall.exe` in the install folder.
