# Backscatter for LightCraft

An unofficial add-on for [LightCraft](https://github.com/storytold/lightcraft). It removes backscatter, the bright
specks a strobe lights up on particles in the water, from the photo you have open.

It finds the animals and keeps off them. On a diver it heals only small lone specks, and keeps off the face, hands and
lettering. Without either, it keeps off the coral and plants, or cleans the whole photo
gently when it finds neither. Everywhere else it puts an ordinary heal spot on each speck. Where there is
open water behind the scene, it also heals faint specks and large blurred blobs, and smooths the haze with a mask.

You can edit it all in LightCraft: the spots in the Remove panel, the smoothing in the Masking panel ("Open water
(backscatter)"). One Undo takes everything away. Your original file is never changed.

For the strongest cleaning, divers included, there is also a filter for PhotoCraft: see
[photocraft/README.md](photocraft/README.md).

## Use it from LightCraft (Mac)

1. Build the app: `mac/make-app.sh`. It makes `Backscatter.app` in this folder.
2. In LightCraft, open Settings > External Editing and type the full path of `Backscatter.app` into **Other editor**.
3. Quit LightCraft and open `Backscatter.app`. It opens LightCraft so that the add-on can reach it. Do this instead of
   opening LightCraft itself whenever you want to use the add-on.
4. Open a photo, right-click it and choose **Edit In > Open Original in Other Editor (RAW, no copy)**.

"Edit in Other Editor" is not the one: it makes a copy of the photo first.

## Use it from the Terminal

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

## Install

Needs [Rust](https://rustup.rs) and LightCraft 0.24 in the Applications folder:

```sh
cargo install --path .
```

Finding the animal uses LightCraft's AI model for masks (SAM 3). LightCraft offers to download it the first time you
make an Object or Describe mask.

## Good to know

- While LightCraft is open with `--control`, any program on this computer can control it, without a password. Open it
  the normal way when you aren't using the add-on.
- Everything runs on your computer. The add-on makes no network requests except to LightCraft on the same machine.
- Bright pebbles on sand or reef can be taken for specks. Large soft blobs in front of a reef and the
  tiniest specks may stay.
- Specks in front of an animal stay: that area is protected. On a diver, larger specks and those beside gear stay, and
  a tiny shiny detail can be taken for a speck.
- Hundreds of heals make LightCraft slower on that photo.

## Development

`cargo test` runs the real `lightcraft-cli` in throwaway sessions, so it never touches your library. Set
`LIGHTCRAFT_CLI` if LightCraft isn't in the Applications folder.

The speck search comes from the LightCraft branch `backscatter-remove`, and the way heals pick their source from
LightCraft itself, both under LightCraft's licence. Not affiliated with the LightCraft project.

Licensed under either of [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
