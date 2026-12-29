# Backscatter for PhotoCraft and LightCraft

Removes backscatter, the bright specks a strobe lights up on particles in the water, from underwater photos. There are two
tools here. Both are unofficial add-ons for free, open-source photo apps.

| | PhotoCraft plug-in | LightCraft add-on |
|---|---|---|
| Best for | Divers, heavy backscatter, your best photos | Quick cleanups of fish, reef and open water |
| How it cleans | Changes the pixels of a copy | Adds heal spots that you can change one by one |
| Start it from | PhotoCraft's Filter menu | LightCraft's Edit In menu, or the Terminal |
| Runs on | Made for Mac, Windows and Linux; tested on a Mac | Mac |
| File | `Backscatter.wasm` | `Backscatter.app` |

Not sure? Start with the PhotoCraft plug-in.

## Get the files

- **Download:** open the newest green run of the [PhotoCraft plug-in](../../actions/workflows/build.yml) or the
  [LightCraft add-on](../../actions/workflows/mac.yml) and scroll down to **Artifacts**. You need to be signed in to
  GitHub, and downloads expire after 90 days. Unzip what you get.
- **Or build them:** see [Build](#build).

## Set up the PhotoCraft plug-in

You need [PhotoCraft](https://github.com/storytold/photocraft). [LightCraft](https://github.com/storytold/lightcraft) is
optional.

1. Put `Backscatter.wasm` in a folder where it can stay, such as `PhotoCraft Plug-ins` in your Documents.
2. In PhotoCraft, open **Preferences > Plugins…**, turn on **Use Additional Plug-ins Folder** and set **Additional
   Plug-ins Folder** to the full path of that folder. Then quit PhotoCraft and open it again.
3. Open a copy of your photo. From LightCraft, **Photo > Edit In > Edit in PhotoCraft** (Shift-Command-E) makes one. If
   PhotoCraft asks about a colour profile, keep **Use the embedded profile**.
4. Choose **Filter > Plug-ins > Remove Backscatter…**, start with the settings as they are, and save.

**Filter > Plug-ins > Install Plug-in…** also works, but PhotoCraft 0.24.6 forgets a plug-in added that way when you quit.
Newer versions keep it.

PhotoCraft can't be used while the plug-in runs, about 15 seconds for a 12-megapixel photo. Let it finish.

The settings and limits are in [photocraft/README.md](photocraft/README.md).

## Set up the LightCraft add-on (Mac)

You need LightCraft 0.24 in the Applications folder. The download is for Macs with Apple silicon.

1. Put `Backscatter.app` where it can stay. A downloaded copy isn't signed by an Apple developer, so macOS may refuse to
   open it: try once, then allow it in System Settings > Privacy & Security.
2. In LightCraft, open **Settings > General**, scroll down to **External Editing** and type the full path of
   `Backscatter.app` into **Other editor**.
3. Quit LightCraft and open `Backscatter.app`. It opens LightCraft so that the add-on can reach it. Do this instead of
   opening LightCraft itself whenever you want to use the add-on.
4. Open a photo, right-click it and choose **Edit In > Open Original in Other Editor (RAW, no copy)**. "Edit in Other
   Editor" is not the one: it makes a copy of the photo first.

Finding animals and divers uses LightCraft's AI model for masks (SAM 3). LightCraft offers to download it the first time
you make an Object or Describe mask.

### What it does

It finds the animals and keeps off them. On a diver it heals only small lone specks, and keeps off the face, hands and
lettering. Without either, it keeps off the coral and plants, or cleans the whole photo gently when it finds neither.
Everywhere else it puts an ordinary heal spot on each speck. Where there is open water behind the scene, it also heals
faint specks and large blurred blobs, and smooths the haze with a mask.

You can edit it all in LightCraft: the spots in the Remove panel, the smoothing in the Masking panel ("Open water
(backscatter)"). One Undo takes everything away. Your original file is never changed.

### Use it from the Terminal

1. Quit LightCraft, then open it so that the add-on can reach it:

   ```sh
   open -a LightCraft --args --control 7980
   ```

2. Open a photo in LightCraft.
3. Run:

   ```sh
   backscatter
   ```

| Option | |
|---|---|
| `--sensitivity N` | 0 to 100. Higher also finds fainter specks. Default 50 |
| `--no-subject` | Don't protect an animal, diver or plants: heal specks everywhere |
| `--specks-only` | Only heal specks: don't look for open water or smooth its haze |
| `--photo FILE` | Only go ahead when this file is the photo that is open |
| `--port N` | The port LightCraft was opened with. Default 7980 |

To try another sensitivity, undo first: a second run adds to the heals that are already there.

### Good to know

- While LightCraft is open with `--control`, any program on this computer can control it, without a password. Open it
  the normal way when you aren't using the add-on.
- Everything runs on your computer. The add-on makes no network requests except to LightCraft on the same machine.
- Bright pebbles on sand or reef can be taken for specks. Large soft blobs in front of a reef and the
  tiniest specks may stay.
- Specks in front of an animal stay: that area is protected. On a diver, larger specks and those beside gear stay, and
  a tiny shiny detail can be taken for a speck.
- Hundreds of heals make LightCraft slower on that photo.

## Build

Needs [Rust](https://rustup.rs).

- **PhotoCraft plug-in:** `rustup target add wasm32-unknown-unknown`, then `photocraft/build.sh`. It makes
  `photocraft/Backscatter.wasm`.
- **LightCraft add-on:** `mac/make-app.sh` makes `Backscatter.app`. For the Terminal: `cargo install --path .`

## Development

`cargo test` tests the add-on, and the same in `photocraft` tests the plug-in. The add-on's tests run the real
`lightcraft-cli` in throwaway sessions, so they never touch your library; without LightCraft they are skipped. Set
`LIGHTCRAFT_CLI` if LightCraft isn't in the Applications folder. GitHub tests and builds the plug-in on
every push to `main`, and the add-on when its files change.

The add-on's speck search was first written as a change to LightCraft, and the way heals pick their source comes from
LightCraft itself, both under LightCraft's licence. Not affiliated with the LightCraft or PhotoCraft projects.

Licensed under either of [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
