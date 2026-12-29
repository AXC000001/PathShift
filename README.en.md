<p align="center"><img src="assets/icon.png" width="96" alt="PathShift"></p>

# PathShift

*[Versión en español](README.md)* · 🤖 **Programmed with AI** ([Credits](#credits))

[![CI](https://github.com/AXC000001/PathShift/actions/workflows/ci.yml/badge.svg)](https://github.com/AXC000001/PathShift/actions/workflows/ci.yml)

A **Windows 11** desktop app for managing folder links (symlinks, junctions and
hardlinks). Its main use is **moving heavy folders** (for example from
`%APPDATA%` or `%LOCALAPPDATA%`) **to another drive** and leaving a link behind,
so programs keep working as if nothing had changed.

> The interface is available in **English and Spanish**: it follows the Windows
> language, and you can change it in Settings (🌐 Idioma / Language).

## What it does

- **Link only**: creates symlinks to one or more existing folders.
- **Move folder**: copies the folder to the destination,
  verifies the copy, sets the original aside and leaves a link. Before that it **checks everything
  by itself**, without touching anything: permissions, open programs and how much free space
  each drive will have. You can also **drag folders** from File Explorer onto the window.
- **Several folders in one go**: «+ Add» turns them into a list. They go to one place; press
  one to send it somewhere else or under another name. They move one by one: if one fails it goes
  back to its place and the others continue. If PathShift closes unexpectedly, it remembers the
  ones that were left.
- **Master folder**: when several have the same name (for example, those of one program in
  `Program Files` and in `AppData`), it offers to keep them together in a single folder. You can
  also group any you like. Each one keeps its link, and the master folder is renamed from
  «My links» without breaking anything.
- **When something is in the way**: it says which program has the folder open and lets you close it
  right there, like pressing its X. If a permission is missing, it opens again as administrator with
  what you already chose. If the program has no window (or in expert mode) it can also force it to close, with a warning first. It never closes
  Windows programs.
- On those two pages you choose where from, where to and the link type on the left, and a panel on
  the right always tells you **what is next**: the steps, how it will end up, the progress and the result.
- **Shortcuts and drives**, in a card that opens when the mouse is over it. Shortcuts keep the
  folders you usually move things out of and the ones you move them to: press them or drag
  them onto the fields. Drives show how full each one is and how it will end up
  after moving.
- **Your way**: the menu starts at the top and can sit on the left, right or bottom. The card can be dragged
  to either side, it can stay always visible or hidden (Ctrl + B shows it; the key can be changed), and its shortcuts
  and drives can be a list or a grid. Each part scrolls and resizes on its own.
- **Add quickly**: drag the folders, copy them in File Explorer and paste them with Ctrl + V, or
  select them all and use «Move with PathShift» in the right-click menu (turn it on in Settings).
- **Temporary shortcuts**: the last places where you saved something appear in «To» until PathShift
  closes; press «+» to keep them.
- **Keyboard and Help**: every key can be changed, and F1 opens an offline Help that explains each
  error: what happened, how your data is and what to do.
- **Effects your way**: four styles, or each effect on its own (on or off, strength and speed). If
  Windows has animations turned off, PathShift does not move either.
- **No interruptions**: while it copies, the PC does not go to sleep on its own. The screen can turn off. If you want, it turns off the PC when it finishes.
- **In the tray** (optional, off by default): when you close the window, PathShift stays next to the clock. A running copy keeps going and tells you when it is done.
- **My links**: lists past operations and the state of each link
  (OK, broken, drive disconnected). The ones with the same name, or in the same master folder, are
  shown together as a group; nothing moves on the drive. From there you can:
  - **Undo**: bring the data back to its original place.
  - **Free space**: send the original's backup copy to the Recycle Bin, one by one, for the ones you
    tick or for all that work. The space comes back when you empty the Recycle Bin.
  - **Repair**: if the destination drive changed letter (e.g. `D:` -> `E:`),
    find it by its volume serial number and recreate the link. If a program replaced
    the link with a new folder (it often happens after an update), it is set aside as
    `*.pathshift-new`, without deleting it, and the link is put back.
  - **Remove from the list** the links that no longer exist, when their files are gone too. Nothing
    is deleted, and it is not offered while the drive is disconnected.
  - **Show** only part of the list, and **sort** it.
  - **Clear history** of finished operations that leave nothing on disk.
  - See **how much you moved off each drive**, and open the source or destination
    in File Explorer.
- **Find links** that PathShift did not create and register them for watching.
- **Progress on the taskbar** while copying; when it finishes, the icon flashes if you
  are in another window.
- **Right-click a folder > «Move with PathShift»** (optional, off by default; in
  Windows 11 it is under «Show more options»). Turn it on in Settings, and turn it off
  before deleting PathShift.
- **Check for updates** with a button. It is the only thing that connects to the
  internet (it asks GitHub for the latest version), and only when you press it; nothing
  is downloaded or installed.
- **Settings**: colors (light or dark like Windows by default; also Abyss, Deep blue, Retro, Dark or Light), interface size (from 50 to 200 %, or a custom one with fine tuning, on top of the Windows scale; also with
  Ctrl + / Ctrl −), language, default destination folder and link type,
  symlink permission status, the folder where PathShift keeps its data and an optional
  **expert mode**.

## Safety

PathShift is built not to lose data:

- Every step is written to a **journal** before it happens. If something fails
  (or the power goes out) the operation is **rolled back** and everything is
  left as it was.
- The original is **not deleted**: it is renamed to `*.pathshift-bak` until you
  choose to free the space, and then it goes to the **Recycle Bin**.
- Forbidden paths: drive roots, `C:\Windows`, `Program Files`, the user profile
  root and Microsoft Store apps.
- No folder walk ever follows links, and only one module in the code can delete.

> **Close the application** that uses the folder before moving it (check the
> icons next to the clock too). If something is using it, PathShift tells
> you which program it is before copying anything.

### Expert mode

In settings you can "fire the nanny": confirmation dialogs go away and
dangerous options can be turned on (one-click move, allow program folders, keep no
backups, delete forever), each with its own warning. Use it only if you know what
you are doing: **you can lose data**.

## Symlink, junction or hardlink

| Type | Folders | Other drive | Permissions |
|---|---|---|---|
| Junction (default) | Yes | Yes (local) | None |
| Symlink | Yes | Yes | Developer Mode or administrator |
| Hardlink | No (files only) | No | None |

PathShift works with folders, so in practice it uses **Junction** or
**Symlink**; Hardlink is listed but the plan blocks it and explains why.

To create symlinks, turn on Windows **Developer Mode**
(Settings > System > For developers) or run PathShift as administrator. The
settings tab tells you whether you already have permission.

## Building from source

You need [Rust](https://rustup.rs) with the MSVC toolchain (Visual Studio Build
Tools with "Desktop development with C++").

```powershell
cargo build --release
```

The executable ends up in `target\release\pathshift.exe`. App data (journal and
settings) is stored in `%LOCALAPPDATA%\PathShift`, or in the folder you choose in
Settings.

Tests:

```powershell
cargo test
```

The icon is generated by `assets/make-icon.ps1`.

## Contributing

Anyone can propose changes: fork the repository, create a branch and open a
pull request. GitHub builds it and runs clippy and the tests automatically on
every pull request; nothing gets into the project unless the author reviews
and accepts it.

UI texts live in Spanish/English pairs in the code:
`t("texto", "text")` or `tr!("… {x} …", "… {x} …")` (see `src/core/i18n.rs`).

## Credits

> 🤖 **Programmed with AI.** All of PathShift's code was written by
> **Claude** (an AI model by [Anthropic](https://www.anthropic.com)).

- **Idea, design, decisions and real-world testing**: [AXC000001](https://github.com/AXC000001)
- **Programming**: Claude (Anthropic), using [Claude Code](https://claude.com/claude-code)

Every feature was tested on a real Windows machine before being called done.
Still, review the code if you are going to rely on it: that is why it is open.

## License

[GPL-3.0](LICENSE). You may use, study, modify and share PathShift; modified
versions you distribute must remain free under the same license.

Provided **without any warranty**. Keep backups of anything important.

The font is [Noto Sans](https://github.com/notofonts/latin-greek-cyrillic), by The Noto Project Authors, under the
[SIL Open Font License 1.1](assets/fonts/OFL.txt).
