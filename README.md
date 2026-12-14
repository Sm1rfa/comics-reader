# Comics Reader

A comic book reader for **PocketBook Verse Pro Color** (and other PocketBook e-readers), written in Rust,
with **panel-by-panel zoom**. It also runs on Windows as a simulator of the e-reader screen.

Reads fixed-layout / image **EPUB** (like the Calibre-made Dog Man books) and **CBZ**.

## Reading

| Where | Gesture | What happens |
|---|---|---|
| Whole page | **tap a panel** (or the gutter next to it) | zoom into that panel (guided reading starts) |
| Whole page | swipe ← → | previous / next page |
| Page without panels | tap left quarter / elsewhere | previous / next |
| Whole page | long-press, swipe ↑ ↓ | menu |
| Zoomed panel | tap right ⅔, swipe ← | next panel (moves to the next page at the end) |
| Zoomed panel | tap left ⅓, swipe → | previous panel |
| Zoomed panel | swipe ↑ ↓, Back key | back to the whole page |
| Anywhere | long-press | menu |

In guided reading, each new page is shown whole first (setting **Page first**). The next tap then zooms in to panel 1.
The page around the zoomed panel is faded (**Fade around**) so the panel stands out.

Other features:
- **Blank pages are skipped.** Book 1 has an empty page after every real page.
- **White margins are cropped** so the art fills the screen.
- **Colour boost** raises saturation, because Kaleido colour e-ink looks washed out otherwise.
- **Flash every N** sets how often the screen does a full refresh to clear ghosting.
- Reading position is remembered for each book. On the reader, the app reopens the last book you read.
- The menu has a progress bar (tap it to jump), −10 / −1 / +1 / +10 buttons, the settings and a Library button.
- **English and Bulgarian.** The app follows the reader's system language. The **Език / Lang** button in the menu
  switches it by hand (`lang` in `state.txt`: `auto`, `en` or `bg`).

## Try it on Windows

```powershell
cargo run --release -- "P:\Книги\Жоро за Киндъл\Dogman\epub"
```

The mouse acts as your finger: click is a tap, drag is a swipe, and holding the button for more than 0.65 s is a long press.
You can also use these inputs:
- ← → / PgUp PgDn / mouse wheel: previous / next
- right-click or M: menu
- Esc: back
- Q: quit

Options:
- `--kaleido`: imitates the colour screen (16 grey levels, colour at half resolution, muted)
- `--scale 0.5`: window size
- `--size 1072x1448`: screen resolution
- `--lang bg`: Bulgarian interface (default English; the menu button also switches it)

Debug panel detection (writes PNGs with numbered panel boxes):

```powershell
cargo run --release -- --panels out --pages 40 "P:\Книги\Жоро за Киндъл\Dogman\epub\Dog Man 01 - Dog Man.epub"
```

## Build for the PocketBook

One-time setup:

```powershell
pip install --user ziglang
cargo install cargo-zigbuild
rustup target add armv7-unknown-linux-gnueabi
```

Then run `.\build-pocketbook.ps1`. It creates `dist\comics-reader.app`. No PocketBook SDK is needed, because
the app loads the firmware's `libinkview.so` at runtime.

Install:
1. Connect the reader by USB.
2. Copy `comics-reader.app` into the `applications` folder.
3. Copy your comics anywhere on the reader or its SD card.

The app scans `/mnt/ext1` and `/mnt/ext2` for comic EPUBs and CBZs; text-only EPUBs are ignored.
Start it from the **Applications** menu.

Settings, progress and cover thumbnails are kept in `system/config/comics-reader/`.
If something goes wrong, look at `log.txt` in that folder. `state.txt` there can be edited by hand. If colours come out
with red and blue swapped, set `swap_rb` to `1` in it.

## Publishing to the BG Store

`store.json` describes the app for [BG Store](https://github.com/Sm1rfa/bgstore): names and texts in English and
Bulgarian, the settings folder, and the `libinkview.so` functions it needs. The required ones match the `req!` list
in `src/platform/pocketbook.rs`, and the optional ones match the `opt!` list. If you change those lists, update
`store.json` too.

### Automatic releases (GitHub Actions)

`.github/workflows/release.yml` runs on every push to `main`:
1. It runs the tests.
2. It builds for the PocketBook.
3. It publishes release **v1.0.0**, then v1.0.1, v1.0.2 and so on. **Actions → Run workflow** can bump the minor or
   major number instead, or set an exact version.

Each release carries the signed store files and `comics-reader.zip` for installing by hand: unzip it and copy
`comics-reader.app` into the reader's `applications` folder. GitHub doesn't accept `.app` files as release assets. The changelog is made from
the commit messages since the last release. Pull requests are only built, not released.

It needs the repository secret **`BGSTORE_SIGNING_KEY`**: the contents of `%USERPROFILE%\.bgstore\signing.key`.
If `Sm1rfa/bgstore` is private, it also needs **`BGSTORE_REPO_TOKEN`**, a token that can read it.

### Releasing by hand

To make a release from this PC instead:

```powershell
.\release.ps1 -Version 0.1.0
```

It builds the reader app, then uses the store's `bgstore-publish` (signing with your key in
`%USERPROFILE%\.bgstore`) to write `comics-reader-0.1.0.zip`, `manifest.json` and `manifest.json.sig` into
`release\`. Create the GitHub release `v0.1.0` in `Sm1rfa/comics-reader` and attach the three files. Raise
`version` in `Cargo.toml` with each release; the script warns if it doesn't match.

## Code layout

- `src/book.rs`: EPUB / CBZ page lists
- `src/panels.rs`: margin, panel and blank-page detection. It flood-fills the paper through the gutters, so every
  piece of artwork ends up in a panel. Oversized regions are split along mostly-white gutters. Strips of a
  neighbouring page in magazine scans are ignored. Illustrated text pages are shown whole. It also sets the
  reading order.
- `src/pages.rs`: background decoding and prefetch
- `src/app.rs`: library, reader and menu (no platform code)
- `src/i18n.rs`: English and Bulgarian texts
- `src/render.rs`: frame buffer, fast resize, text (embedded Fira Sans, OFL)
- `src/platform/desktop.rs`: Windows simulator (minifb)
- `src/platform/pocketbook.rs`: InkView backend
