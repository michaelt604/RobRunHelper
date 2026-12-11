# Rob Run Helper

A small Windows companion app for the game Rob Run. It sits in the tray, notices when the game starts, keeps harvest and lab timers, and (in progress) draws thin highlight boxes over collection items in the inventory.

The app never touches the game. It only lists process names, reads the screen, and reads the game's log and save files.

## Status

| Part | State |
| --- | --- |
| Tray app, starts with Windows, single instance, low memory while idle | Built, not yet tried on a real PC |
| Game start/stop detection | Built. Program name `ROB RUN.exe` is an assumption |
| Timers (one per grow room, reactor, freezer, Cargo Workbench) with notifications | Built |
| Settlement tax timer: starts when tax is collected at the Debt Collectors' Van (`tax_point` in the log), with its own switch | Built from a real log line. The wait defaults to 60 minutes, a player-reported figure the game does not publish, and can be changed on the Timers page |
| On-screen timers over the game (left, under the minimap), with a switch and size in Settings | Built. Icons are read from the player's own game install; a PNG in `icons/` in the app's config folder replaces one |
| Grow room, Chem Lab and Jail time calculators | Built. Several numbers are estimates, see `crates/core/src/balance.rs`. Page pictures are read from the player's own game install (a PNG in `icons/ui/` replaces one); without them plain controls are drawn |
| Raid calculator | Built. Decoders needed for each building or fence with the fuses you pick, and what your own decoders open. Numbers are community figures (`raid_targets` in `crates/core/src/balance.rs`); its Settings switch hides the page |
| Overlay window (click-through, hides on scroll, redraws when settled) | Built with a test mode that draws sample boxes |
| Recognising the open inventory and collection items | Not built |
| Collections set progress: sets by tier, how many times each can be packed, where each item was last seen, what is missing | Built. Counts come from what the app saw in the bag and in storages and car trunks opened in a settlement (`stock.rs`); stack counts are read from the tile corners (`vision/stacks.rs`). Tested on screenshots, not yet in live play |
| Auto-starting timers from the game log (`Use target` lines, with the hands lines telling loading from collecting). On start the app catches up on the last two hours of the log | Built from a real log |
| Run log (city runs with outcome, length, survival rate) from the game log | Built, checked against two real logs |
| Run value from the bag total on the inventory screen | Built. Reading the total works on a real screenshot; not yet tried through a whole run |
| Session recap when the game closes | Built, not yet tried on a real PC |
| Hotkey peek (hold a key in game to see timers) | Built. The panel draws correctly on a real PC; not yet tried over the game |
| Installer and self-update from GitHub releases | Built. Releases are published in this repository; copies installed before the move also check the old `rob-run-helper-releases` repository |

## Game pictures

The app ships none of the game's art. On start, and whenever the game starts, it finds Rob Run's install (from the game's own `Player.log`, else Steam's library list), reads the item icons and a few other pictures from the game's asset bundles, and keeps them in `game-art/` in its config folder. They are read again when the game's files change. Reading takes about a second. The code is in `crates/core/src/gamefiles/` (a small reader for Unity bundles) and `src-tauri/src/gameart.rs`.

## Layout

- `crates/core`: the game model and all decision logic, with unit tests. No OS or UI code. Runs anywhere.
  - `balance.rs`: every game number in one place, each marked as known, community figure or placeholder.
  - `grow.rs`, `lab.rs`, `jail.rs`: the calculators.
  - `timers.rs`, `state.rs`: timers and everything saved between runs.
  - `overlay.rs`: the state machine that decides when boxes may be shown (never in a stale position) and the box painter.
  - `grid.rs`: where inventory slots are on screen.
  - `gamelog.rs`: follows `Player.log` and recognises grow table, reactor, freezer and workbench use and tax collection.
  - `gamefiles/`: reads the item icons and other pictures from the game's own files.
  - `pills.rs`: the on-screen timers: which to show, in what order, and the painter (bundled Barlow Condensed font, OFL).
  - `runs.rs`: turns the log into city runs (outcome, length, value) and session totals.
  - `bag.rs`: picks the bag total out of text read from the inventory header.
  - `peek.rs`: the hold-a-key panel: when it shows, what it says, where things go.
- `src-tauri`: the Windows app (Tauri 2). Tray, window, game watcher, overlay window, on-screen timer window (`hud`), updater.
  - `runlog.rs`: its own thread. Replays and follows the log, reads the bag total, saves runs to `runs.json`, opens the recap window.
  - `bagreader.rs`, `gamewin.rs`: find the game window, copy a strip of the screen and read it with the text recogniser built into Windows.
  - `peek/`: the click-through peek window. Checks the key with `GetAsyncKeyState` only while the game runs.
  - `probe.rs`: `rob-run-helper.exe --probe [seconds]` writes a self-check of the screen reading and panel drawing to `%TEMP%\rob-run-helper-probe` without showing anything.
- `ui`: the window's pages, plain TypeScript with no framework.

## Develop

Needs Rust, Node 22 and, on Windows, the WebView2 runtime (part of Windows 10 and 11).

```
npm install
cargo test -p rob-run-core    # logic tests, any OS
cargo run -p rob-run-core --example runlog -- Player.log   # print the runs found in a game log
npm run tauri dev             # run the app (Windows)
npm run tauri build           # build the installer (Windows)
```

The item recognition tests need screenshots and item pictures, which are the game's art and so are not in the repository. Build the pictures from your own install with `cargo run --release -p rob-run-core --example game_icons -- "<Rob Run>/ROB RUN_Data/StreamingAssets/aa/StandaloneWindows64" <folder>/templates.bin`, put your screenshots in the same folder and set `ROB_RUN_TEST_DATA=<folder>`. Without it those tests pass without checking anything.

`npm run tauri build` needs `TAURI_SIGNING_PRIVATE_KEY` set, because update packages are signed.

## Release

Bump `version` in the root `Cargo.toml` and `package.json`, tag `vX.Y.Z` on `main` and push the tag. The Release workflow builds the installer and a signed update package into a draft release in this repository. Publishing the draft makes installed copies update, and its page is where people download the installer.

The workflow needs one secret, `TAURI_SIGNING_PRIVATE_KEY` (the updater key). Installed copies look here first and at the old `michaelt604/rob-run-helper-releases` repository second.

## License

The code is under the [MIT License](LICENSE). The bundled font, Barlow Condensed, is under the SIL Open Font License (`crates/core/assets/BarlowCondensed-OFL.txt`).

Rob Run and its images belong to the game's makers. This project is a fan-made helper and is not affiliated with or endorsed by them.

## Code signing policy

See [CODE_SIGNING_POLICY.md](CODE_SIGNING_POLICY.md).
