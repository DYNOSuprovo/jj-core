# The living picture

A native Windows program (Win32, GDI+, C++17, no further library) that shows a JJ network on the desktop and gives the wallet a window. It listens to the node
on this computer. A click on a colour opens its room: amber wallet, mining and swaps, turquoise messages, green mail, violet names and sites.

## What it does and does not do

- It holds no key. Everything that needs the wallet is done by `jjnet`, started for one job at a time; the password goes to it through a pipe, never on a command line,
  and is wiped after use. Only `jjnet` opens the keystore.
- Before anything is sent the full terms are shown and the amount (or the name) has to be typed again (`confirm.h`, `swaps.h`). What is signed is what was shown.
- What others can see: while a swap or an offer is open in the room, the node asks its peers for new words every few seconds. A peer can tell from this that somebody
  at this node waits for a word about an offer, but not for which address (`src/node/offers.rs`).
- Text from the network, from a site or from another program is shown as plain text at most; an error sentence it does not know goes to the log, not to the screen.
- It talks to the node on this computer (`127.0.0.1`) and to nobody else. An answer that points elsewhere is not followed; one that is broken, too large or too slow is
  not read (`data.h`). JSON with a key that stands twice, or that is written with an escape, is refused: another program could read it differently.
- A site's request is made anew from the fields that the window showed (`gateway.h`), and `jjnet` takes no others (`src/strict.rs`).
- A chain without a name is the real JJ chain only if its first block is the known one; any other is an unknown private network, and no wallet is opened there.
- Swaps are for test coins and networks with a name only.
- Nothing is written on the picture itself. It does not start with Windows unless that is switched on in its menu.

## Folders from somebody else

A node's folder decides which network it joins, whom it calls and who is paid for what this computer mines. What is defended against, and what is not:

- **A folder that somebody else made, until and at the user's yes.** Nothing starts its node without a question that says what it will do. It may bring `rules.json`,
  `join.json` and `zincir.jsonl`; with any other file in it, one that a node writes for itself, there is no question and no start: the names are shown and the setup is offered.
  Only a folder whose place is in `jjnet`'s own list already gets the question, with the sentence that it holds a whole node. A node of your own from before there was a list is noted
  once by hand: `jjnet folder --data <dir>` gives the digest, then `jjnet folder-yes <dir> <digest> own`.
- **Links.** Before the yes none is followed: a folder that is a link, or one of whose three files is, is not listed and not looked into.
- **Files in the JJ folder that an archive can bring**, the list of places (`nodes.json`) and the settings. A path in them is no permission, it reaches `jjnet` as one argument, and it
  is refused before the first look at it if it does not lead to a disk of this computer: a look at a share would already be a connection.
- **Not defended: the folder of a node after it is ours, against somebody who can write into it.** An archive unpacked over one's own node folder is outside of this, as with every
  node program. If rules, options, key or a decision about a halt change there, the question comes again; that is an extra, and no promise about the other files.

## Build

    build.bat [out.exe]          the program
    build.bat <out.exe> check    with the trial options (`JJ_DENETIM`); never for users
    cargo build --release        `jjnet.exe` with the picture inside (`build.rs`); `jjnet picture` or a double-click opens it
    python -X utf8 texts.py      every text for the screen has its English; a window that asks for a yes reads nothing but the variables on its list
    python options.py <out.exe>  the user's program has no trial option
    python attacks.py <check build of jjnet.exe>   a node that means harm, from outside; `JJ_PICTURE_CHECK=1 cargo build --release` makes that build
    python -X utf8 clicks.py <check build of jjnet.exe>   every click on the picture and on its icon, on the whole program, on a desktop of its own; in CI also the
                                 program for users, with the mouse itself
    python -X utf8 ../tests/picture_trials.py <the finished jjnet.exe> --mouse --language tr|en   the program for users beside a real node: the rooms used,
                                 closing, starting with Windows. Only on the runners of GitHub (`windows.yml`, `release.yml`): it takes the mouse, the profile and settings of Windows
    python -X utf8 shots.py <check build of jjnet.exe> <folder>   an image of every window and of the setup in both languages, to look at them together; needs Pillow, and playwright for the setup

**A trial shows nothing on the screen of whoever uses the computer.** A check build puts no icon and no notice beside the clock and does not open as a whole picture or a setup, unless it runs
on a runner (`CI=true`) or, for the picture, on a desktop of its own. Without `--ag-klasor` it knows no settings: those of the user are neither read nor written, and `--kendini-dene` ends with code 4. The windows of a trial stand far outside the screen and have no button in the taskbar. The program sees to that itself, whatever script starts it. What `attacks.py` starts ends with it.

**Give people only what `scripts/repro-build.sh` made** (`docs/RELEASING.md`): it builds a commit, never a changed folder, and never with the trial options. A file from
`build.bat` or a plain `cargo build` is for the one who built it.

## Files

One program in parts. `jj.cpp` includes them in this order, and each uses what the ones above it have.

| File | What |
|---|---|
| `program.h` | the program's own file, its options, where `jjnet` is |
| `shape.h` | random numbers, the shape |
| `draw.h` | drawing surface, the still layer |
| `language.h`, `english.h` | choosing the language; the English of every text |
| `waves.h` | swaying, the logo |
| `live.h` | what moves: rewards, transactions, sparks |
| `data.h` | JSON reader, requests to the node, threads |
| `node.h` | reads the node, log of the program |
| `window.h` | the window on the desktop, zoom, menu |
| `wallet.h` | starts `jjnet`, turns its lines into Turkish |
| `unseen.h` | characters that a text to be signed or sent may not hold; the wallet program reads the same list |
| `jobs.h` | the jobs of each colour, unread marks, fee question, mining |
| `gateway.h` | requests of sites to the wallet, warnings of the node |
| `records.h` | real records at the tips |
| `passage.h`, `room.h` | going into a colour, the room, choosing a network |
| `news.h` | notices of Windows: one way for all of them, one at a time; the title is JJ, the text one short sentence that says what has happened |
| `panels.h` | look and parts of the small windows |
| `wallet_window.h` | making a wallet, the 24 words |
| `confirm.h` | request of a site, fee, last check before sending |
| `network_window.h` | state of the network, and the question about a folder |
| `trial.h`, `self_test.h` | check build: images and trials outside the screen; the picture tries its own rules |
| `swaps.h` | the swap desk |
| `tray.h` | closing, icon next to the clock |
| `watch.h` | typed passwords go when the user leaves the computer |
| `jj.cpp` | includes, start, options |

## Words in the names

Names in the code and the texts are Turkish; comments are English. Accents are left out in names.

| | | | |
|---|---|---|---|
| `ac` open | `ad` name | `ag` network | `alan` field |
| `bak` look | `bitti` done | `bekler` waits | `ciz` draw |
| `cuzdan` wallet | `dal` branch | `dene` try | `denetim` check |
| `dil` language | `dongu` loop | `dugme` button | `dugum` node |
| `es` peer | `gecerli` valid | `genis` to wide text | `dar` to UTF-8 |
| `gonder` send | `gorus` view | `govde` body | `gunluk`, `kayit` log |
| `hesap` account | `ilan` offer | `is` job | `isim` name |
| `istek` request | `kapat` close | `kapi` gateway, port | `kasa` keystore |
| `kare` frame | `kazma` mining | `kilit` lock | `kur` set up |
| `miktar`, `tutar` amount | `oda` room | `oku` read | `olay` event |
| `onay` confirmation | `para` money, coin | `parola` password | `pencere` window |
| `perde` curtain | `renk` colour | `sahne` stage | `sart` terms |
| `sekme` tab | `sil` wipe | `sor` ask | `soru` question |
| `takas` swap | `tekerlek`, `teker` wheel | `tepsi` tray | `uc` tip |
| `ucret` fee | `uyari` warning | `yaz` write | `zarf` envelope |
